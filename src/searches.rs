// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The filters and the fields of search views, which contexts turn on: `search_default_mine`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use roxmltree::{Document, Node};

use crate::data;

/// A view with what it adds to a search.
pub(crate) struct Search {
    id: String,
    model: String,
    parent: Option<String>,
    /// Whether it is no extension and shows something else, as a form does.
    is_other: bool,
    names: Vec<String>,
}

/// The search views of all modules.
pub(crate) struct Searches {
    views: Vec<Search>,
}

/// Reads the views in the files that the manifest of a module lists.
pub(crate) fn read(module: &str, directory: &Path) -> Vec<Search> {
    let mut found = Vec::new();
    for file in data::listed(directory) {
        let text = fs::read_to_string(directory.join(file)).unwrap_or_default();
        if !text.contains("ir.ui.view") {
            continue;
        }
        if let Ok(document) = Document::parse_with_options(&text, data::options()) {
            let views = document.descendants();
            let views = views.filter(|node| node.attribute("model") == Some("ir.ui.view"));
            found.extend(views.map(|view| search(module, view)));
        }
    }
    found
}

fn search(module: &str, view: Node<'_, '_>) -> Search {
    let field = |name: &str| {
        let mut fields = view.children();
        fields.find(|one| one.has_tag_name("field") && one.attribute("name") == Some(name))
    };
    let model = field("model").and_then(|one| one.text());
    let parent = field("inherit_id").and_then(|one| one.attribute("ref"));
    let root = field("arch").and_then(|arch| arch.first_element_child());
    let parts = field("arch")
        .into_iter()
        .flat_map(|arch| arch.descendants());
    let named = parts.filter(|part| matches!(part.tag_name().name(), "filter" | "field"));
    Search {
        id: data::full(module, view.attribute("id").unwrap_or_default()),
        model: model.unwrap_or_default().trim().to_owned(),
        parent: parent.map(|id| data::full(module, id)),
        is_other: parent.is_none() && root.is_none_or(|root| !root.has_tag_name("search")),
        names: named
            .filter_map(|part| part.attribute("name"))
            .map(str::to_owned)
            .collect(),
    }
}

impl Searches {
    pub(crate) fn new(views: Vec<Search>) -> Self {
        Self { views }
    }

    /// The names in all views of a model, in what they extend and in what extends them.
    pub(crate) fn names(&self, model: Option<&str>) -> BTreeSet<&str> {
        let by_id: HashMap<_, _> = self.views.iter().map(|one| (&*one.id, one)).collect();
        let parent = |view: &Search| by_id.get(view.parent.as_deref()?).copied();
        // Extensions may extend each other, but not in a circle: Odoo would not load them.
        let is_search = |view: &&Search| {
            let mut parents = std::iter::successors(Some(*view), |one| parent(one));
            !parents.any(|one| one.is_other)
        };
        let views: Vec<_> = self.views.iter().filter(is_search).collect();
        let is_of_model = |one: &&&Search| model.is_none_or(|model| one.model == model);
        let mut taken = HashSet::new();
        for view in views.iter().filter(is_of_model) {
            let parents = std::iter::successors(Some(*view), |one| parent(one));
            taken.extend(parents.map(|one| &*one.id));
        }
        let is_taken = |view: &&&Search| {
            let mut parents = std::iter::successors(Some(**view), |one| parent(one));
            parents.any(|one| taken.contains(&*one.id))
        };
        let views = views.iter().filter(is_taken);
        views
            .flat_map(|one| one.names.iter().map(String::as_str))
            .collect()
    }
}
