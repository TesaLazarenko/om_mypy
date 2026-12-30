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

/// Where a variable surely has a new value: after an assignment, or after a statement whose every way
/// has one.
#[derive(Debug)]
pub(crate) struct Settled {
    /// The line where the statement begins.
    pub(crate) since: usize,
    pub(crate) at: At,
    /// Whether one of the ways leaves the loop instead.
    pub(crate) leaves_loop: bool,
}

/// What a dict ever holds under a key.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// Whether the key is surely there.
    pub(crate) is_sure: bool,
    pub(crate) values: Vec<Span>,
}

/// The keys and the values of a dict; `**base` has no key.
type Items = [(Option<Id>, Id)];

type Known = HashMap<(Id, Moment), Vec<Entry>>;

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
    pub(crate) settled: Vec<Settled>,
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
    /// The places of the assignments of dicts, and the places from which on other code may change
    /// them.
    pub(crate) closed: Vec<(Start, Start)>,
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
        let is_reached = |one: &Settled| {
            let mut inner = self
                .around(from.block)
                .take_while(|block| *block != one.at.block);
            let is_left = |block: usize| {
                self.blocks
                    .get(block)
                    .is_some_and(|one| one.end == End::Loop)
            };
            self.is_around(one.at.block, from.block) && !one.leaves_loop && !inner.any(is_left)
        };
        variable.settled.iter().any(|one| {
            let is_between = from.line < one.since && one.at.line < to.line;
            is_between && (self.is_around(one.at.block, to.block) || is_reached(one))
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
            Some((before, rows)) if before.line < at.line => {
                !self.is_seen(rows, &mut HashSet::new())
            }
            _ => self.may_be_given(variable, at),
        }
    }

    /// Whether the function itself writes all dicts of a list.
    fn is_seen(&self, id: Id, met: &mut HashSet<Name>) -> bool {
        match &self.node(id).kind {
            Kind::Name(Some(name)) => {
                let Some(variable) = self.variables.get(*name) else {
                    return false;
                };
                let mut all = variable.assigned.iter().chain(&variable.added);
                let is_own = !variable.is_given && !variable.is_unclear;
                !met.insert(*name)
                    || (is_own
                        && !variable.assigned.is_empty()
                        && all.all(|(_, value)| self.is_seen(*value, met)))
            }
            Kind::List(items) | Kind::Joined(_, items) => {
                items.iter().all(|item| self.is_seen(*item, met))
            }
            Kind::Made(item) | Kind::Last(item) | Kind::Star(item) => self.is_seen(*item, met),
            Kind::Dict(_) | Kind::Literal(_) => true,
            _ => false,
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
        self.held(id, when, &mut Known::new())
    }

    /// The entries of a value; `known` has those that are found already, so that a list that holds
    /// itself leads to an end.
    fn held(&self, id: Id, when: Moment, known: &mut Known) -> Vec<Entry> {
        if let Some(found) = known.get(&(id, when)) {
            return found.clone();
        }
        known.insert((id, when), Vec::new());
        let mut found = Vec::new();
        self.add_entries(id, when, known, &mut found);
        let mut met = HashSet::new();
        found.retain(|one| met.insert((one.key, one.value)));
        known.insert((id, when), found.clone());
        found
    }

    fn add_entries(&self, id: Id, when: Moment, known: &mut Known, found: &mut Vec<Entry>) {
        match &self.node(id).kind {
            Kind::Name(_) => {
                if let Some(variable) = self.variable(id) {
                    self.add_held(variable, when, known, found);
                }
            }
            Kind::Joined(joint, values) => {
                let when = joint.moment(when);
                for value in values {
                    found.extend(self.held(*value, when, known));
                }
            }
            Kind::List(items) => {
                for item in items {
                    found.extend(self.held(*item, when, known));
                }
            }
            Kind::Made(item) | Kind::Last(item) => found.extend(self.held(*item, when, known)),
            Kind::Star(item) => found.extend(self.held(*item, when.copied(), known)),
            Kind::Dict(items) => {
                for (index, (key, value)) in items.iter().enumerate() {
                    if let Some(key) = *key {
                        found.push(Entry {
                            key,
                            value: *value,
                            is_own: true,
                            is_added: false,
                        });
                        continue;
                    }
                    let later = items.iter().skip(index);
                    let later: HashSet<_> =
                        later.filter_map(|(key, _)| self.text((*key)?)).collect();
                    let base = self.held(*value, when.copied(), known).into_iter();
                    found.extend(
                        base.filter(|one| {
                            self.text(one.key).is_none_or(|key| !later.contains(key))
                        }),
                    );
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
        known: &mut Known,
        found: &mut Vec<Entry>,
    ) {
        let loops: Vec<_> = variable
            .loops
            .iter()
            .filter_map(|name| self.variables.get(*name))
            .collect();
        if variable.is_emptied || loops.iter().any(|one| one.is_emptied) {
            return;
        }
        let mut held = Vec::new();
        if let Some((at, over)) = variable.over.filter(|(at, _)| at.line < when.seen.line) {
            held.extend(self.held(over, when.before(at), known));
        } else if !variable.is_unclear {
            self.add_written(variable, when, |value, when| {
                held.extend(self.held(value, when, known));
            });
        }
        let is_own = !self.is_foreign(variable, when.seen);
        if !variable.is_unclear || (variable.is_given && variable.assigned.is_empty()) {
            held.extend(self.items(variable, when, is_own, known));
        }
        for one in &loops {
            if one
                .over
                .is_some_and(|(at, _)| self.counts(variable, at, when))
            {
                let is_own = is_own && !self.is_foreign(one, when.until);
                held.extend(self.items(one, Moment::of(when.until), is_own, known));
            }
        }
        let is_removed = |one: &Entry| {
            let mut all = std::iter::once(variable).chain(loops.iter().copied());
            self.text(one.key)
                .is_some_and(|key| all.any(|one| one.removed.contains(key)))
        };
        held.retain(|one| !is_removed(one));
        found.extend(held);
    }

    /// What the code puts into the dicts of a variable.
    fn items(
        &self,
        variable: &Variable,
        when: Moment,
        is_own: bool,
        known: &mut Known,
    ) -> Vec<Entry> {
        let mut found = Vec::new();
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
                let merged = self.held(*dict, Moment::of(*at), known).into_iter();
                found.extend(merged.map(|one| Entry {
                    is_own: one.is_own && is_own,
                    ..one
                }));
            }
        }
        found
    }

    /// All that a dict ever holds under a key; nothing when other code may have changed the dict.
    pub(crate) fn kept(&self, owner: Start, key: &str) -> Kept {
        let variable = self
            .variable_at(owner)
            .filter(|one| self.is_closed(one, owner));
        variable
            .and_then(|one| self.kept_in(one, key))
            .unwrap_or_default()
    }

    fn kept_in(&self, variable: &Variable, key: &str) -> Option<Kept> {
        let is_key = |one: Id| self.text(one) == Some(key);
        if variable.inner.iter().any(|(_, one, _)| is_key(*one)) {
            return None;
        }
        let mut found = Kept {
            is_sure: !variable.removed.contains(key),
            values: Vec::new(),
        };
        let mut add = |items: &Items| {
            let own = items.iter().filter(|(one, _)| one.is_some_and(is_key));
            let count = found.values.len();
            found
                .values
                .extend(own.map(|(_, value)| self.node(*value).span));
            found.values.len() > count
        };
        let mut is_everywhere = true;
        for (_, id) in &variable.assigned {
            for dict in self.dicts(*id)? {
                is_everywhere &= add(dict);
            }
        }
        for (_, id) in &variable.merged {
            if let Kind::Dict(items) = &self.node(*id).kind {
                add(items);
            }
        }
        for (_, one, value) in &variable.items {
            add(&[(Some(*one), *value)]);
        }
        found.is_sure &= is_everywhere;
        Some(found)
    }

    /// The dicts that a value may be, when all of them are written there with all their keys.
    fn dicts(&self, id: Id) -> Option<Vec<&Items>> {
        match &self.node(id).kind {
            Kind::Dict(items) => items
                .iter()
                .all(|(key, _)| key.is_some())
                .then(|| vec![&items[..]]),
            Kind::Joined(Joint::Either, values) => {
                let all: Option<Vec<_>> = values.iter().map(|value| self.dicts(*value)).collect();
                Some(all?.concat())
            }
            _ => None,
        }
    }

    /// Whether only the function itself could change the dict that a variable has at a place.
    fn is_closed(&self, variable: &Variable, owner: Start) -> bool {
        let is_known = !variable.is_unclear && !variable.is_given;
        let is_plain = is_known && !variable.closed.is_empty();
        let mut dicts = variable.closed.iter().zip(&variable.assigned);
        is_plain
            && variable.closed.len() == variable.assigned.len()
            && dicts.all(|((start, until), (at, _))| {
                if *start < owner {
                    return owner < *until;
                }
                // Only a loop comes back to a place before the assignment.
                let is_loop = |block: usize| self.blocks.get(block).is_some_and(|one| one.is_loop);
                !self.around(at.block).any(is_loop)
            })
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
