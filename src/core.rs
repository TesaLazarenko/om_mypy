// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The questions of the plugin.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::iter;
use std::num::NonZero;
use std::os::unix::fs::MetadataExt;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use om_struct::{
    DefinitionRef, Gap, Lookup, MemberContent, ModelKind, ModelRef, ModuleRef, Project, Snapshot,
    Version, View,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::calls::{Call, Checked, Given, clean_id};
use crate::check::{Check, Finding, model_name};
use crate::compared::Kinds;
use crate::controllers;
use crate::data;
use crate::domain::{Place, unknown_key};
use crate::field::{self, FieldType};
use crate::hooks::{self, Hook};
use crate::layout::{Laid, Stubs, lay_out, unavailable};
use crate::lines::Span;
use crate::made::Makers;
use crate::names::{Walk, hint, no_field, walk};
use crate::orm;
use crate::reader;
use crate::searches::{self, Searches};
use crate::source::{Source, Spot};
use crate::stub::stub;
use crate::written::Written;
use crate::xml::{self, DataFinding};

/// A message with its error code.
type Complaint = (&'static str, String);

/// An assignment that mypy has to read in another way, as Python gets it.
type OpenedParts = (Span, bool, Vec<(Span, &'static str)>);

/// Records that modules declare under the names of others: for each id the modules and the models.
type Lent = HashMap<String, Vec<(String, String)>>;

/// The classes of a model as a module sees them.
#[pyclass(frozen, get_all, module = "om_mypy._native")]
pub(crate) struct Records {
    /// The full names in the order of attribute lookup.
    classes: Vec<String>,
    /// Whether the first class has all the others in its own bases.
    is_whole: bool,
    /// The fields that no class writes: those of `_inherits` and of Odoo itself.
    extra: Vec<String>,
}

/// What one state of the files tells.
struct State {
    snapshot: Snapshot,
    /// When the reading of the files began, in seconds since 1970.
    began: i64,
    views: HashMap<String, Option<View>>,
    sources: HashMap<PathBuf, Arc<Source>>,
    /// The values of the file that mypy checks now.
    written: Option<(String, Arc<Written>)>,
    field_classes: Vec<String>,
    /// The names that classes in directories of tests give to models; read when asked for.
    test_models: Option<Arc<HashSet<String>>>,
    /// Found when asked for.
    provided: Option<Arc<Provided>>,
    fingerprints: HashMap<String, String>,
    view_fingerprints: HashMap<String, Option<u64>>,
    /// The keys that methods of a class take out of values, by the full name of the class.
    taken_out: Option<Arc<HashMap<String, BTreeSet<String>>>>,
    /// The parameters that fields may have.
    parameters: Option<Arc<BTreeSet<String>>>,
    /// The names of the fields of all models.
    fields: Option<Arc<BTreeSet<String>>>,
    /// The modules with a dependency that is not here.
    partial: Option<Arc<HashSet<String>>>,
    /// The selections that modules may add keys to.
    selections: Option<Arc<Selections>>,
    /// The search views of all modules.
    searches: Option<Arc<Searches>>,
    /// The records of data files, by module.
    data: HashMap<String, Arc<data::Records>>,
    /// The files that may create other records, by module.
    makers: HashMap<String, Arc<Makers>>,
    /// The classes that may be controllers, by module.
    controllers: HashMap<String, Arc<Vec<controllers::Class>>>,
    /// Records that a module declares under the name of another one: the id, the module, the model.
    lent: Option<Arc<Lent>>,
}

/// What models give to the abstract models that they take in.
#[derive(Default)]
struct Provided {
    /// Sets of abstract models, one for each class that belongs to models which take them in.
    mixins: Vec<BTreeSet<String>>,
    /// The names of members.
    names: FxHashMap<String, Givers>,
    /// Abstract models that something unreadable takes in: it may give them any name.
    vague: BTreeSet<String>,
}

/// The models that have a selection with the name.
type Selections = FxHashMap<String, BTreeSet<String>>;

/// Who gives a name to abstract models.
#[derive(Default)]
struct Givers {
    /// The places of the sets of abstract models.
    sets: Vec<usize>,
    /// All models of the sets, found when asked for.
    mixins: OnceLock<BTreeSet<String>>,
}

/// Everything the plugin knows about Odoo.
#[pyclass(frozen, module = "om_mypy._native")]
pub(crate) struct Core {
    project: Mutex<Project>,
    state: Mutex<State>,
    /// Held while the fingerprints are being found.
    finding: Mutex<()>,
    odoo: PathBuf,
    /// The directories with the modules of the user.
    addons: Vec<PathBuf>,
    /// The modules that the command names.
    asked: Vec<String>,
}

pub(crate) fn fail(error: &om_struct::Error) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn new(snapshot: Snapshot, began: i64) -> Self {
        Self {
            began,
            field_classes: field_classes(&snapshot),
            test_models: None,
            provided: None,
            fingerprints: HashMap::new(),
            view_fingerprints: HashMap::new(),
            taken_out: None,
            parameters: None,
            fields: None,
            partial: None,
            selections: None,
            searches: None,
            data: HashMap::new(),
            makers: HashMap::new(),
            controllers: HashMap::new(),
            lent: None,
            snapshot,
            views: HashMap::new(),
            sources: HashMap::new(),
            written: None,
        }
    }
}

impl Core {
    fn open(odoo: PathBuf, addons: &[PathBuf], asked: Vec<String>) -> PyResult<Self> {
        let began = now();
        let project = Project::open(&odoo, addons).map_err(|error| fail(&error))?;
        let addons = addons
            .iter()
            .map(fs::canonicalize)
            .collect::<io::Result<_>>()?;
        let state = State::new(project.snapshot(), began);
        Ok(Self {
            project: Mutex::new(project),
            state: Mutex::new(state),
            finding: Mutex::new(()),
            odoo,
            addons,
            asked,
        })
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        lock(&self.state).snapshot.clone()
    }

    /// The models that a module sees; no name stands for a file outside of modules, which sees
    /// everything.
    pub(crate) fn view(&self, module: &str) -> Option<View> {
        if module.is_empty() {
            return Some(self.whole_view());
        }
        if let Some(view) = lock(&self.state).views.get(module) {
            return view.clone();
        }
        let view = self.snapshot().view(module).ok();
        let mut state = lock(&self.state);
        state.views.insert(module.to_owned(), view.clone());
        view
    }

    /// The models of all modules, to tell a missing dependency from a wrong name.
    pub(crate) fn whole_view(&self) -> View {
        let mut state = lock(&self.state);
        if let Some(Some(view)) = state.views.get("") {
            return view.clone();
        }
        let view = state.snapshot.view_all();
        state.views.insert(String::new(), Some(view.clone()));
        view
    }

    pub(crate) fn source(&self, path: &str) -> Arc<Source> {
        let path = PathBuf::from(path);
        let mut state = lock(&self.state);
        let source = state.sources.entry(path).or_insert_with_key(|path| {
            let text = fs::read_to_string(path).unwrap_or_default();
            Arc::new(Source::new(&text))
        });
        Arc::clone(source)
    }

    /// Why a selection has no such key.
    pub(crate) fn key_error(
        &self,
        module: &str,
        model: &str,
        name: &str,
        key: &str,
    ) -> Option<String> {
        unknown_key(name, &self.field(module, model, name)?.keys?, key)
    }

    /// Why a file cannot refer to a record, unless it asks for the module of the record.
    pub(crate) fn record_error(
        &self,
        module: &str,
        id: &str,
        wanted: &str,
        path: &str,
    ) -> Option<Complaint> {
        let owner = id.split('.').next().unwrap_or_default();
        if self.is_asked(path, owner) || self.is_asked(path, id) {
            return None;
        }
        if !self.sees(module, owner) && self.asks_for_module(path, owner) {
            return None;
        }
        if self.snapshot().module(owner).is_none() && self.asks_for_strange(path) {
            return None;
        }
        self.missing_record(module, id, wanted)
    }

    /// The values of a file; mypy checks one file at a time.
    fn written(&self, path: &str) -> Arc<Written> {
        if let Some((known, written)) = &lock(&self.state).written
            && known == path
        {
            return Arc::clone(written);
        }
        let closed = &self.source(path).closed;
        let text = fs::read_to_string(path).unwrap_or_default();
        let written = Arc::new(reader::read(&text, closed));
        lock(&self.state).written = Some((path.to_owned(), Arc::clone(&written)));
        written
    }

    /// Checks something in a file of a module.
    fn checked(&self, module: &str, path: &str, check: impl FnOnce(&mut Call<'_>)) -> Checked {
        let Some(view) = self.view(module) else {
            return Checked::default();
        };
        let mut call = Call {
            core: self,
            module,
            path,
            view,
            source: self.source(path),
            written: self.written(path),
            found: Checked::default(),
            met: HashSet::new(),
        };
        check(&mut call);
        call.found
    }

    /// Whether a model has the field or may have it.
    pub(crate) fn has_field(&self, model: &ModelRef<'_>, name: &str) -> bool {
        !matches!(model.field(name), Lookup::Absent)
            || self.is_implied_link(model, name)
            || (model.kind() == ModelKind::Abstract && self.is_provided(model.name(), name))
    }

    /// Whether a file asks if the name is there, or the module that gives the name to the model.
    fn is_expected(&self, path: &str, model: &str, name: &str) -> bool {
        if self.is_asked(path, name) {
            return true;
        }
        let whole = self.whole_view();
        let Some(model) = whole.model(model).found() else {
            return false;
        };
        let mut declaring = model
            .linearization()
            .filter(|class| class.members().any(|member| member.name() == name))
            .peekable();
        if declaring.peek().is_none() {
            let mut others = Vec::new();
            for class in model.linearization() {
                others.extend(class.members().map(|member| member.name()));
            }
            return self.may_be_of_absent(path, name, others.into_iter());
        }
        declaring
            .filter_map(|class| class.module())
            .any(|module| self.asks_for_module(path, module.name()))
    }

    /// Whether a name that no source has may come from a module that the file looks for and that is
    /// not here, as those of Enterprise. A name that is close to a known one is a mistake.
    fn may_be_of_absent<'n>(
        &self,
        path: &str,
        name: &str,
        others: impl Iterator<Item = &'n str>,
    ) -> bool {
        let source = self.source(path);
        let mut modules = source.modules.iter();
        modules.any(|module| self.snapshot().module(module).is_none())
            && hint(name, others).is_empty()
    }

    /// Whether a file asks if the module is there: by its name, by a model that it declares or by
    /// one of its records.
    fn asks_for_module(&self, path: &str, module: &str) -> bool {
        self.asked_modules(&self.source(path)).contains(module)
    }

    fn asked_modules(&self, source: &Source) -> BTreeSet<String> {
        let whole = self.whole_view();
        let models = source
            .asked
            .iter()
            .filter_map(|name| whole.model(name).found());
        let owners = models.flat_map(|model| model.declared_by());
        let owners = owners.map(|owner| owner.name().to_owned());
        let givers = source
            .asked
            .iter()
            .filter_map(|name| self.first_writer(name));
        let named = source.asked.iter().chain(&source.optional);
        named
            .chain(&source.modules)
            .cloned()
            .chain(owners)
            .chain(givers)
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// The module without which no model has the name: the others that write it depend on this one.
    fn first_writer(&self, name: &str) -> Option<String> {
        let snapshot = self.snapshot();
        let is_writer = |module: &ModuleRef<'_>| {
            let mut classes = module.definitions();
            classes.any(|class| class.member(name).is_some())
        };
        let writers = snapshot.modules().filter(is_writer);
        let writers: Vec<_> = writers.map(|module| module.name()).collect();
        let is_first = |module: &&&str| writers.iter().all(|other| self.sees(other, module));
        writers.iter().find(is_first).map(|name| (*name).to_owned())
    }

    /// The selections that modules may add keys to: the models by the name of the field.
    fn selections(&self) -> Arc<Selections> {
        if let Some(known) = &lock(&self.state).selections {
            return Arc::clone(known);
        }
        let snapshot = self.snapshot();
        let mut found = Selections::default();
        for class in snapshot.modules().flat_map(|module| module.definitions()) {
            let Some(model) = model_name(&class).filter(|_| class.inherit().is_some()) else {
                continue;
            };
            for member in class.members() {
                if matches!(member.content(), MemberContent::Field(field) if field.kind() == "selection")
                {
                    let models = found.entry(member.name().to_owned()).or_default();
                    models.insert(model.to_owned());
                }
            }
        }
        Arc::clone(lock(&self.state).selections.insert(Arc::new(found)))
    }

    /// The keys that a selection has when all modules are installed.
    pub(crate) fn other_keys(&self, model: &str, field: &str) -> Vec<String> {
        let whole = self.whole_view();
        let model = whole.model(model).found();
        let field = model.and_then(|model| model.field(field).found());
        let version = whole.snapshot().version();
        field
            .and_then(|field| FieldType::new(&field, version).keys)
            .unwrap_or_default()
    }

    /// Whether the field is the link of `_inherits` that no class declares: Odoo 17 and 18 add it.
    fn is_implied_link(&self, model: &ModelRef<'_>, name: &str) -> bool {
        self.snapshot().version() < Version::V19
            && model
                .linearization()
                .filter_map(|class| class.inherits())
                .any(|parents| parents.iter().any(|(_, link)| *link == name))
    }

    /// Whether some model that takes in the abstract one gives the name.
    pub(crate) fn is_provided(&self, mixin: &str, name: &str) -> bool {
        let provided = self.provided();
        provided.vague.contains(mixin)
            || provided
                .mixins(name)
                .is_some_and(|mixins| mixins.contains(mixin))
    }

    fn provided(&self) -> Arc<Provided> {
        if let Some(known) = &lock(&self.state).provided {
            return Arc::clone(known);
        }
        let found = Arc::new(Provided::new(&self.whole_view()));
        Arc::clone(lock(&self.state).provided.insert(found))
    }

    /// Whether a test declares the model: tests load such classes themselves.
    fn is_test_model(&self, model: &str) -> bool {
        self.test_models().contains(model)
    }

    fn test_models(&self) -> Arc<HashSet<String>> {
        if let Some(known) = &lock(&self.state).test_models {
            return Arc::clone(known);
        }
        let found = Arc::new(test_models(&self.snapshot()));
        Arc::clone(lock(&self.state).test_models.insert(found))
    }

    /// What modules outside of the dependencies tell about the words in the files of a module:
    /// messages name the owner of a model and trust mixins whose models have a name.
    fn hash_outside(&self, module: &str, hasher: &mut DefaultHasher) {
        let snapshot = self.snapshot();
        let Some(module) = snapshot.module(module) else {
            return;
        };
        let provided = self.provided();
        let test_models = self.test_models();
        let whole = self.whole_view();
        let selections = self.selections();
        let is_known = |word: &str| {
            provided.names.contains_key(word)
                || selections.contains_key(word)
                || test_models.contains(word)
                || whole.model(word).found().is_some()
        };
        provided.vague.hash(hasher);
        self.is_partial(module.name()).hash(hasher);
        self.controllers_below(module.name()).hash(hasher);
        self.parameters().hash(hasher);
        if let Some(view) = self.view(module.name()) {
            let taken_out = self.taken_out();
            let classes = view.models().flat_map(|model| model.linearization());
            for keys in classes.filter_map(|class| taken_out.get(class.qualified_name())) {
                keys.hash(hasher);
            }
        }
        let mut asked = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let assets = for_browsers(Path::new(module.path()));
        let files = python_files(Path::new(module.path()).to_owned());
        let texts = files
            .iter()
            .map(|file| fs::read_to_string(file).unwrap_or_default());
        let texts: Vec<_> = texts.collect();
        for (file, text) in files.into_iter().zip(&texts) {
            if assets.iter().any(|one| file.starts_with(one)) {
                text.hash(hasher); // The stamp does not tell when such a file changes.
            }
            let source = Source::new(text);
            ids.extend(source.ids.iter().cloned());
            asked.extend(self.asked_modules(&source));
            for (_, _, name) in &source.searched {
                self.search_error(module.name(), None, name).hash(hasher);
            }
            let is_strange = |id: &String| {
                let owner = id.split('.').next().unwrap_or_default();
                snapshot.module(owner).is_none()
            };
            let has_strange = source.ids.iter().any(is_strange);
            let path = file.to_string_lossy().into_owned();
            lock(&self.state).sources.insert(file, Arc::new(source));
            if has_strange {
                self.asks_for_strange(&path).hash(hasher);
            }
        }
        for name in asked {
            self.view_fingerprint(&name).hash(hasher);
        }
        for id in ids {
            self.record(&id).hash(hasher);
            self.missing_record(module.name(), &id, "").hash(hasher);
        }
        let known = words(&texts).into_iter().filter(|word| is_known(word));
        let known: BTreeSet<_> = known.collect();
        let nothing = BTreeSet::new();
        for word in known {
            for model in selections.get(word).into_iter().flatten() {
                (model, self.other_keys(model, word)).hash(hasher);
            }
            let mixins = provided.mixins(word).unwrap_or(&nothing);
            let model = whole.model(word).found();
            let is_in_tests = test_models.contains(word);
            if !mixins.is_empty() || model.is_some() || is_in_tests {
                (word, mixins, is_in_tests).hash(hasher);
                for owner in model.iter().flat_map(ModelRef::declared_by) {
                    owner.name().hash(hasher);
                }
            }
        }
    }

    /// The fingerprints of the modules that the command names and of their dependencies.
    fn find_fingerprints(&self) {
        let _finding = lock(&self.finding);
        if !lock(&self.state).fingerprints.is_empty() {
            return;
        }
        let snapshot = self.snapshot();
        let mut names: Vec<_> = if self.asked.is_empty() {
            let own = snapshot.modules().map(|module| module.name());
            own.filter(|name| self.is_checked(name)).collect()
        } else {
            self.asked.iter().map(String::as_str).collect()
        };
        let mut found: BTreeSet<_> = names.iter().copied().collect();
        while let Some(name) = names.pop() {
            let depends = snapshot.module(name).into_iter();
            let depends = depends.flat_map(|module| module.depends());
            names.extend(depends.filter(|name| found.insert(name)));
        }
        thread::scope(|scope| {
            scope.spawn(|| self.provided());
            scope.spawn(|| self.taken_out());
            scope.spawn(|| self.test_models());
        });
        let names: Vec<_> = found.into_iter().collect();
        let fingerprints = in_parallel(&names, |name| self.new_fingerprint(name));
        let names = names.into_iter().map(str::to_owned);
        let mut state = lock(&self.state);
        state.fingerprints.extend(names.zip(fingerprints));
    }

    fn new_fingerprint(&self, module: &str) -> String {
        let mut hasher = DefaultHasher::new();
        env!("CARGO_PKG_VERSION").hash(&mut hasher);
        for other in self.snapshot().modules() {
            other.name().hash(&mut hasher);
        }
        lock(&self.state).field_classes.hash(&mut hasher);
        self.view_fingerprint(module).hash(&mut hasher);
        if self.is_checked(module) {
            self.hash_outside(module, &mut hasher);
        }
        format!("{:016x}", hasher.finish())
    }

    fn view_fingerprint(&self, module: &str) -> Option<u64> {
        if let Some(known) = lock(&self.state).view_fingerprints.get(module) {
            return *known;
        }
        // The files of Odoo are only followed, so most of their views are needed once.
        let found = if self.is_checked(module) {
            self.view(module).map(|view| view.fingerprint())
        } else {
            let view = self.snapshot().view(module).ok();
            view.map(|view| view.fingerprint())
        };
        let mut state = lock(&self.state);
        state.view_fingerprints.insert(module.to_owned(), found);
        found
    }

    fn taken_out(&self) -> Arc<HashMap<String, BTreeSet<String>>> {
        if let Some(known) = &lock(&self.state).taken_out {
            return Arc::clone(known);
        }
        let found = Arc::new(taken_out(&self.whole_view()));
        Arc::clone(lock(&self.state).taken_out.insert(found))
    }

    fn parameters(&self) -> Arc<BTreeSet<String>> {
        if let Some(known) = &lock(&self.state).parameters {
            return Arc::clone(known);
        }
        let found = Arc::new(field::parameters(&self.odoo, &self.whole_view()));
        Arc::clone(lock(&self.state).parameters.insert(found))
    }

    /// Why a field cannot have a parameter: Odoo only warns of it in the log.
    pub(crate) fn parameter_error(&self, module: &str, name: &str) -> Option<String> {
        let known = self.parameters();
        if known.is_empty() || known.contains(name) || self.is_partial(module) {
            return None;
        }
        let public = known.iter().map(String::as_str);
        let hint = hint(name, public.filter(|one| !one.starts_with('_')));
        Some(format!("Fields have no parameter \"{name}\"{hint}"))
    }

    fn all_fields(&self) -> Arc<BTreeSet<String>> {
        if let Some(known) = &lock(&self.state).fields {
            return Arc::clone(known);
        }
        let whole = self.whole_view();
        let fields = whole.models().flat_map(|model| model.fields());
        let found = Arc::new(fields.map(|field| field.name().to_owned()).collect());
        Arc::clone(lock(&self.state).fields.insert(found))
    }

    /// Why `default_name` in a context gives no value: no model has such a field.
    pub(crate) fn default_error(&self, module: &str, name: &str) -> Option<String> {
        let known = self.all_fields();
        if known.contains(name)
            || self.is_partial(module)
            || self.is_in_code(module, &[format!("default_{name}")])
        {
            return None;
        }
        let hint = hint(name, known.iter().map(String::as_str));
        Some(format!(
            "No Odoo model has a field \"{name}\" for \"default_{name}\"{hint}"
        ))
    }

    fn searches(&self) -> Arc<Searches> {
        if let Some(known) = &lock(&self.state).searches {
            return Arc::clone(known);
        }
        let snapshot = self.snapshot();
        let modules: Vec<_> = snapshot.modules().collect();
        let read = in_parallel(&modules, |module| {
            searches::read(module.name(), Path::new(module.path()))
        });
        let found = Arc::new(Searches::new(read.into_iter().flatten().collect()));
        Arc::clone(lock(&self.state).searches.insert(found))
    }

    /// Why `search_default_name` in a context turns nothing on: no search view, or none of the
    /// model that is shown, has such a filter or field.
    pub(crate) fn search_error(
        &self,
        module: &str,
        model: Option<&str>,
        name: &str,
    ) -> Option<String> {
        let searches = self.searches();
        let known = searches.names(model);
        let key = format!("search_default_{name}");
        if known.is_empty()
            || known.contains(name)
            || self.is_partial(module)
            || self.is_in_code(
                module,
                &[
                    format!("('{key}'"),
                    format!("(\"{key}\""),
                    format!("'{key}' in "),
                    format!("\"{key}\" in "),
                ],
            )
        {
            return None;
        }
        let hint = hint(name, known.iter().copied());
        let owner = model.map(|model| format!(" of \"{model}\""));
        let owner = owner.unwrap_or_default();
        Some(format!(
            "No search view{owner} has a filter or a field \"{name}\"{hint}"
        ))
    }

    /// Whether the code of the module or of what it depends on has one of the words.
    fn is_in_code(&self, module: &str, words: &[String]) -> bool {
        let Some(view) = self.view(module) else {
            return true;
        };
        let modules: Vec<_> = view.modules().collect();
        let found = in_parallel(&modules, |module| {
            let files = python_files(PathBuf::from(module.path()));
            let mut texts = files
                .into_iter()
                .filter_map(|file| fs::read_to_string(file).ok());
            texts.any(|text| words.iter().any(|word| text.contains(word)))
        });
        found.contains(&true)
    }

    /// Whether a method of the model that takes values takes the key out of them.
    pub(crate) fn is_taken_out(&self, model: &ModelRef<'_>, key: &str) -> bool {
        let taken_out = self.taken_out();
        model.linearization().any(|class| {
            taken_out
                .get(class.qualified_name())
                .is_some_and(|keys| keys.contains(key))
        })
    }

    /// The records that the data files of a module create.
    fn data(&self, module: &ModuleRef<'_>) -> Arc<data::Records> {
        if let Some(known) = lock(&self.state).data.get(module.name()) {
            return Arc::clone(known);
        }
        let found = Arc::new(data::read(module.name(), Path::new(module.path())));
        let mut state = lock(&self.state);
        let kept = state.data.entry(module.name().to_owned()).or_insert(found);
        Arc::clone(kept)
    }

    /// Whether the files of a module may create a record that its data files do not have.
    fn is_made(&self, module: &ModuleRef<'_>, id: &str, is_strange: bool) -> bool {
        let known = lock(&self.state).makers.get(module.name()).cloned();
        let makers = known.unwrap_or_else(|| {
            let found = Arc::new(Makers::read(Path::new(module.path())));
            let mut state = lock(&self.state);
            Arc::clone(
                state
                    .makers
                    .entry(module.name().to_owned())
                    .or_insert(found),
            )
        });
        makers.make(id, is_strange)
    }

    fn lent(&self) -> Arc<Lent> {
        if let Some(known) = &lock(&self.state).lent {
            return Arc::clone(known);
        }
        let snapshot = self.snapshot();
        let modules: Vec<_> = snapshot.modules().collect();
        let read = in_parallel(&modules, |module| {
            data::read_lent(module.name(), Path::new(module.path()))
        });
        let mut found = Lent::new();
        for (module, records) in modules.iter().zip(read) {
            for (id, model) in records {
                let owner = (module.name().to_owned(), model);
                found.entry(id).or_default().push(owner);
            }
        }
        let found = Arc::new(found);
        Arc::clone(lock(&self.state).lent.insert(found))
    }

    /// The module that creates the record with an XML id, and the model of the record.
    pub(crate) fn record(&self, id: &str) -> Option<(String, String)> {
        let snapshot = self.snapshot();
        let (prefix, name) = id.split_once('.')?;
        let owner = snapshot.module(prefix)?;
        let records = self.data(&owner);
        let known = records.get(id).cloned();
        let known = known.or_else(|| data::reflected(name).map(str::to_owned));
        if let Some(model) = known.or_else(|| self.parent_record(&records, id)) {
            return Some((prefix.to_owned(), model));
        }
        self.lent().get(id)?.first().cloned()
    }

    /// The model of a record that Odoo creates for `_inherits` or a field with `delegate=True`:
    /// `base.user_admin_res_partner`.
    fn parent_record(&self, records: &data::Records, id: &str) -> Option<String> {
        let whole = self.whole_view();
        id.match_indices('_').find_map(|(at, _)| {
            let model = whole.model(records.get(id.get(..at)?)?).found()?;
            let parents = model.linearization().filter_map(|class| class.inherits());
            let names = parents.flatten().map(|(parent, _)| parent.to_owned());
            let links = model.fields().filter(|one| field::is_set(one, "delegate"));
            names
                .chain(links.filter_map(|link| field::comodel(&link)))
                .find(|parent| id.get(at + 1..) == Some(&parent.replace('.', "_")))
        })
    }

    /// The classes of a module that may be controllers.
    fn own_controllers(&self, module: &ModuleRef<'_>) -> Arc<Vec<controllers::Class>> {
        if let Some(known) = lock(&self.state).controllers.get(module.name()) {
            return Arc::clone(known);
        }
        let found = Arc::new(controllers::read(module.name(), Path::new(module.path())));
        let name = module.name().to_owned();
        let mut state = lock(&self.state);
        state.controllers.insert(name, Arc::clone(&found));
        found
    }

    /// The classes of what a module depends on that may be controllers, in the order of loading;
    /// nothing for a module without controllers.
    fn controllers_below(&self, module: &str) -> Vec<controllers::Class> {
        let snapshot = self.snapshot();
        let own = snapshot.module(module);
        let Some(view) = own
            .filter(|own| !self.own_controllers(own).is_empty())
            .and_then(|_| self.view(module))
        else {
            return Vec::new();
        };
        let below = view.modules().filter(|other| other.name() != module);
        let found = below.map(|other| self.own_controllers(&other).to_vec());
        found.flatten().collect()
    }

    /// Whether something that the module depends on is not here, so nobody can tell what is missing.
    pub(crate) fn is_partial(&self, module: &str) -> bool {
        if let Some(known) = &lock(&self.state).partial {
            return known.contains(module);
        }
        let found: HashSet<_> = unavailable(&self.snapshot()).into_keys().collect();
        let is_partial = found.contains(module);
        lock(&self.state).partial = Some(Arc::new(found));
        is_partial
    }

    /// Whether a module comes with another one.
    fn sees(&self, module: &str, other: &str) -> bool {
        self.view(module)
            .is_none_or(|view| view.modules().any(|visible| visible.name() == other))
    }

    /// Why a module cannot refer to a record. `wanted` begins the name of the model that the
    /// record must have.
    pub(crate) fn missing_record(&self, module: &str, id: &str, wanted: &str) -> Option<Complaint> {
        let (prefix, name) = id.split_once('.')?;
        if name.is_empty()
            || prefix.starts_with("__")
            || name.starts_with(|first: char| first.is_ascii_digit())
        {
            return None; // `groups="."`, exported records, accounts of a company.
        }
        let snapshot = self.snapshot();
        let Some((owner, model)) = self.record(id) else {
            let owner = snapshot.module(prefix);
            if owner.is_none() && self.is_partial(module) {
                return None;
            }
            let makers = [owner, snapshot.module(module)];
            if makers
                .iter()
                .flatten()
                .any(|one| self.is_made(one, id, owner.is_none()))
            {
                return None;
            }
            let records = owner.map(|module| self.data(&module));
            let ids = records.iter().flat_map(|records| records.keys());
            let hint = hint(id, ids.map(String::as_str));
            return Some(("odoo-xmlid", format!("Unknown XML id \"{id}\"{hint}")));
        };
        if !model.starts_with(wanted) {
            let message =
                format!("XML id \"{id}\" is a record of \"{model}\", not of \"{wanted}\"");
            return Some(("odoo-xmlid", message));
        }
        // Nobody is in a group that is not there.
        if wanted == GROUPS || self.sees(module, &owner) || self.is_partial(module) {
            return None;
        }
        let lent = self.lent(); // Reads the data of all modules, so it comes after the quick answer.
        let mut lenders = lent.get(id).into_iter().flatten();
        if lenders.any(|(lender, _)| self.sees(module, lender)) {
            return None;
        }
        // Another module writes the record of `prefix` that code creates.
        if owner != prefix
            && self.sees(module, prefix)
            && let Some(first) = snapshot.module(prefix)
            && self.is_made(&first, id, false)
        {
            return None;
        }
        let message = format!(
            "XML id \"{id}\" belongs to the module \"{owner}\", which is not among the \
             dependencies of \"{module}\""
        );
        Some(("odoo-depends", message))
    }

    /// Why `sale.model_sale_order` stands for no model.
    pub(crate) fn missing_reflected(&self, module: &str, id: &str) -> Option<Complaint> {
        let name = id.rsplit('.').next()?.strip_prefix("model_")?;
        let is_same = |model: &str| model.replace('.', "_") == name;
        let view = self.view(module)?;
        let is_absent = matches!(view.model(&name.replace('_', ".")), Lookup::Absent);
        if !is_absent || view.models().any(|model| is_same(model.name())) {
            return None;
        }
        let whole = self.whole_view();
        if let Some(model) = whole.models().find(|model| is_same(model.name())) {
            return self.missing_model(module, model.name());
        }
        if self.test_models().iter().any(|model| is_same(model)) {
            return None;
        }
        let ids: Vec<_> = view
            .models()
            .map(|model| model.name().replace('.', "_"))
            .collect();
        let hint = hint(name, ids.iter().map(String::as_str));
        Some(("odoo-xmlid", format!("Unknown XML id \"{id}\"{hint}")))
    }

    /// Why a module cannot use a model.
    pub(crate) fn missing_model(&self, module: &str, model: &str) -> Option<Complaint> {
        let view = self.view(module)?;
        let is_seen = !matches!(view.model(model), Lookup::Absent) && !only_extended(&view, model);
        if is_seen || self.is_partial(module) {
            return None;
        }
        let whole = self.whole_view();
        let owners: Vec<_> = whole.model(model).found().map_or_else(Vec::new, |found| {
            found.declared_by().map(|owner| owner.name()).collect()
        });
        if let [first, ..] = owners[..] {
            let message = format!(
                "Odoo model \"{model}\" belongs to the module \"{first}\", which is not among \
                 the dependencies of \"{module}\""
            );
            return Some(("odoo-depends", message));
        }
        if self.is_test_model(model) {
            return None;
        }
        let names: Vec<_> = view.models().map(|other| other.name()).collect();
        let hint = hint(model, names.into_iter());
        Some((
            "odoo-model",
            format!("Unknown Odoo model \"{model}\"{hint}"),
        ))
    }
}

impl Provided {
    fn new(whole: &View) -> Self {
        let models: Vec<_> = whole.models().collect();
        let takers = in_parallel(&models, Taker::new);
        let mut found = Self::default();
        let mut classes: HashMap<&str, (&DefinitionRef<'_>, BTreeSet<&str>)> = HashMap::new();
        let mut unwritten = Vec::new();
        for taker in takers.iter().flatten() {
            if taker.is_vague {
                found
                    .vague
                    .extend(taker.mixins.iter().copied().map(str::to_owned));
            }
            for class in &taker.classes {
                let known = classes.entry(class.qualified_name());
                let (_, mixins) = known.or_insert_with(|| (class, BTreeSet::new()));
                mixins.extend(&taker.mixins);
            }
            unwritten.push((&taker.mixins, taker.unwritten.clone()));
        }
        let classes: Vec<_> = classes.into_values().collect();
        let written = in_parallel(&classes, |(class, _)| {
            class.members().map(|one| one.name()).collect::<Vec<_>>()
        });
        let written = classes.iter().map(|(_, mixins)| mixins).zip(written);
        for (mixins, names) in written.chain(unwritten) {
            let at = found.mixins.len();
            found
                .mixins
                .push(mixins.iter().copied().map(str::to_owned).collect());
            for name in names {
                if let Some(known) = found.names.get_mut(name) {
                    known.sets.push(at);
                } else {
                    let new = Givers {
                        sets: vec![at],
                        ..Givers::default()
                    };
                    found.names.insert(name.to_owned(), new);
                }
            }
        }
        found
    }

    /// The abstract models that get the name from models which take them in.
    fn mixins(&self, name: &str) -> Option<&BTreeSet<String>> {
        let givers = self.names.get(name)?;
        Some(givers.mixins.get_or_init(|| {
            let sets = givers.sets.iter().filter_map(|at| self.mixins.get(*at));
            sets.flatten().cloned().collect()
        }))
    }
}

/// A model that takes in abstract ones.
struct Taker<'v> {
    mixins: BTreeSet<&'v str>,
    classes: Vec<DefinitionRef<'v>>,
    /// The fields that no class of the model writes.
    unwritten: Vec<&'v str>,
    /// Something in the model cannot be read.
    is_vague: bool,
}

impl<'v> Taker<'v> {
    fn new(model: &ModelRef<'v>) -> Option<Self> {
        let classes: Vec<_> = model.linearization().collect();
        let names = classes.iter().filter_map(model_name);
        let mixins: BTreeSet<_> = names.filter(|name| *name != model.name()).collect();
        if mixins.is_empty() {
            return None;
        }
        let is_written = |name: &str| classes.iter().any(|class| class.member(name).is_some());
        let fields = model.fields().map(|field| field.name());
        Some(Self {
            unwritten: fields.filter(|name| !is_written(name)).collect(),
            is_vague: !model.gaps().is_empty(),
            mixins,
            classes,
        })
    }
}

/// The files of Python in a directory and below, apart from links and hidden directories: the
/// cache of mypy has links back to the modules.
fn python_files(directory: PathBuf) -> Vec<PathBuf> {
    files_with(directory, &["py"], &[])
}

/// The files with such ends in a module, apart from those that it gives to browsers: these declare
/// no records, and they take almost half of the directories of Odoo.
pub(crate) fn sources_of(module: &Path, ends: &[&str]) -> Vec<PathBuf> {
    files_with(module.to_owned(), ends, &for_browsers(module))
}

fn for_browsers(module: &Path) -> [PathBuf; 4] {
    ["description", "lib", "src", "tests"].map(|name| module.join("static").join(name))
}

fn files_with(directory: PathBuf, ends: &[&str], skipped: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut directories = vec![directory];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
            let is_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_directory {
                if !is_hidden && !skipped.contains(&path) {
                    directories.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|end| ends.iter().any(|one| end == *one))
            {
                found.push(path);
            }
        }
    }
    found
}

pub(crate) const GROUPS: &str = "res.groups";

/// Whether the rows of the model are those of other tables, often with their ids.
fn is_sql_view(model: &ModelRef<'_>) -> bool {
    let mut settings = model.linearization().filter_map(|class| {
        let mut members = class.members();
        let found = members.find(|member| member.name() == "_auto")?;
        Some(found.extent()?.text().ok()?.contains("False"))
    });
    settings.next().unwrap_or(false)
}

/// The names in texts, with dots and without.
fn words(texts: &[String]) -> FxHashSet<&str> {
    let is_part = |part: char| part.is_alphanumeric() || part == '_' || part == '.';
    let words = texts
        .iter()
        .flat_map(|text| text.split(|part| !is_part(part)));
    let mut found: FxHashSet<_> = words.collect();
    let dotted: Vec<_> = found.iter().filter(|word| word.contains('.')).collect();
    let parts: Vec<_> = dotted.iter().flat_map(|word| word.split('.')).collect();
    found.extend(parts);
    found
}

/// Does the same with every item on all cores; the results are in the order of the items.
pub(crate) fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    let count = cores.min(items.len());
    if count < 2 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    // A free thread takes the next item: some take much longer than others.
    let run = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(at) else {
                return done;
            };
            done.push((at, work(item)));
        }
    };
    let mut found: Vec<_> = thread::scope(|scope| {
        let threads = (0..count).map(|_| scope.spawn(run));
        let started: Vec<_> = threads.collect();
        let ended = started.into_iter().map(|one| match one.join() {
            Ok(results) => results,
            Err(panic) => resume_unwind(panic),
        });
        ended.flatten().collect()
    });
    found.sort_unstable_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, result)| result).collect()
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs().cast_signed())
}

/// The classes that modules put into `odoo.fields`: `fields.Serialized = Serialized`.
fn field_classes(snapshot: &Snapshot) -> Vec<String> {
    let mut found = Vec::new();
    for text in field::written_in(snapshot) {
        for line in text.lines() {
            let parts = line
                .strip_prefix("fields.")
                .and_then(|rest| rest.split_once(" = "));
            if let Some((name, value)) = parts
                && name == value.trim_end()
            {
                found.push(name.to_owned());
            }
        }
    }
    found.sort_unstable();
    found
}

/// The texts of `_name = "…"` in the directories of tests.
fn test_models(snapshot: &Snapshot) -> HashSet<String> {
    let modules: Vec<_> = snapshot
        .modules()
        .map(|module| Path::new(module.path()).join("tests"))
        .collect();
    let found = in_parallel(&modules, |tests| {
        let mut found = Vec::new();
        for file in python_files(tests.clone()) {
            let text = fs::read_to_string(file).unwrap_or_default();
            let names = text.match_indices("_name = ").filter_map(|(at, start)| {
                let (before, rest) = text.split_at(at);
                let is_first = before.rsplit('\n').next()?.trim_start().is_empty();
                let value = rest.lines().next()?.strip_prefix(start)?;
                let quote = value.chars().next().filter(|_| is_first)?;
                value.strip_prefix(quote)?.split(quote).next()
            });
            found.extend(names.map(str::to_owned));
        }
        found
    });
    found.into_iter().flatten().collect()
}

/// The keys that methods which take values take out of them, as in
/// `values.pop("write_off_line_vals")`: such a key need not be a field.
fn taken_out(whole: &View) -> HashMap<String, BTreeSet<String>> {
    // Hundreds of models share a mixin; its methods are read once.
    let mut classes = BTreeMap::new();
    for class in whole.models().flat_map(|model| model.linearization()) {
        classes.entry(class.qualified_name()).or_insert(class);
    }
    let classes: Vec<_> = classes.into_iter().collect();
    let keys = in_parallel(&classes, |(_, class)| keys_taken_out(class));
    let names = classes.into_iter().map(|(name, _)| name.to_owned());
    names
        .zip(keys)
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

fn keys_taken_out(class: &DefinitionRef<'_>) -> BTreeSet<String> {
    const TAKING: [&str; 4] = ["create", "write", "copy", "new"];
    let mut found = BTreeSet::new();
    if !TAKING.iter().any(|name| class.member(name).is_some()) {
        return found;
    }
    // `Extent::text` reads the whole file, so it is asked once and not for each method.
    let text = class.extent().text().unwrap_or_default();
    if !text.contains(".pop(") {
        return found;
    }
    // For Python a lone `\r` ends a line too.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<_> = text.lines().collect();
    let text_of = |name: &str| {
        let extent = class.member(name)?.extent()?;
        let above = class.extent().start_line();
        let first = extent.start_line().checked_sub(above)? as usize;
        let last = extent.end_line().checked_sub(above)? as usize;
        Some(lines.get(first..=last)?.join("\n"))
    };
    for text in TAKING.into_iter().filter_map(text_of) {
        found.extend(popped_keys(&text));
        // `values = self._update_values(values)` takes keys out too.
        let calls = text.split("self.").skip(1);
        for (helper, _) in calls.filter_map(|rest| rest.split_once('(')) {
            if let Some(text) = text_of(helper) {
                found.extend(popped_keys(&text));
            }
        }
    }
    found
}

fn popped_keys(text: &str) -> Vec<String> {
    let keys = text.split(".pop(").skip(1).filter_map(|rest| {
        let quote = rest.chars().next()?;
        let is_text = matches!(quote, '"' | '\'');
        is_text.then(|| rest.get(1..)?.split(quote).next())?
    });
    keys.map(str::to_owned).collect()
}

/// Whether no visible module declares a model that some of them extend.
fn only_extended(view: &View, name: &str) -> bool {
    view.model(name).found().is_some_and(|model| {
        let is_missing = |gap: &Gap| matches!(gap, Gap::MissingParent { .. });
        model.declared_by().next().is_none() && model.gaps().iter().all(is_missing)
    })
}

fn names<'v>(classes: impl Iterator<Item = DefinitionRef<'v>>) -> Vec<String> {
    classes
        .map(|class| class.qualified_name().to_owned())
        .collect()
}

fn fields_of(class: &DefinitionRef<'_>) -> Vec<String> {
    let fields = class
        .members()
        .filter(|member| matches!(member.content(), MemberContent::Field(_)));
    fields.map(|field| field.name().to_owned()).collect()
}

/// The fields that the classes with this name write: a file may have two of them for one model.
fn written_fields(model: &ModelRef<'_>, class: &str) -> Vec<String> {
    let classes = model.linearization();
    let namesakes = classes.filter(|one| one.qualified_name() == class);
    namesakes.flat_map(|one| fields_of(&one)).collect()
}

/// The fields that mypy finds in none of the classes.
fn extra_fields(model: &ModelRef<'_>, classes: &[String]) -> Vec<String> {
    let classes: HashSet<_> = classes.iter().map(String::as_str).collect();
    let fields = model.fields().filter(|field| {
        !field
            .definitions()
            .any(|one| !one.is_implicit() && classes.contains(one.owner().qualified_name()))
    });
    fields.map(|field| field.name().to_owned()).collect()
}

#[pymethods]
impl Core {
    #[new]
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the paths away")]
    fn new(
        python: Python<'_>,
        odoo: PathBuf,
        addons: Vec<PathBuf>,
        asked: Vec<String>,
    ) -> PyResult<Self> {
        python.detach(|| Self::open(odoo, &addons, asked))
    }

    /// Finds the fingerprints ahead of the questions, while mypy does something else.
    fn prepare(&self, python: Python<'_>) {
        python.detach(|| self.find_fingerprints());
    }

    /// Makes the directory in which every module is `odoo.addons.<name>`.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the path away")]
    fn lay_out(&self, root: PathBuf) -> PyResult<Laid> {
        lay_out(&self.snapshot(), &self.odoo, &self.addons, &root, None)
    }

    /// Makes such a directory for editors, with a stub of the models that the modules see and with
    /// changed files of Odoo.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Python gives the values away"
    )]
    fn write_stubs(
        &self,
        root: PathBuf,
        modules: Vec<String>,
        files: HashMap<PathBuf, String>,
    ) -> PyResult<()> {
        let models =
            stub(self, &modules).map_err(|error| PyValueError::new_err(error.to_string()))?;
        let stubs = Stubs { models, files };
        lay_out(
            &self.snapshot(),
            &self.odoo,
            &self.addons,
            &root,
            Some(&stubs),
        )?;
        Ok(())
    }

    /// Reads the sources again when this file is newer than what is known; tells whether the
    /// sources changed.
    fn refresh(&self, path: PathBuf) -> PyResult<bool> {
        let changed = fs::metadata(path).map_or(i64::MAX, |found| found.ctime());
        if changed < lock(&self.state).began {
            return Ok(false);
        }
        let began = now();
        {
            let mut state = lock(&self.state);
            state.data.clear();
            state.makers.clear();
            state.lent = None;
        }
        let before = self.snapshot();
        let mut project = lock(&self.project);
        project.refresh().map_err(|error| fail(&error))?;
        let after = project.snapshot();
        let is_same = !before.has_changed_files()
            && before
                .modules()
                .map(|module| (module.name(), module.depends().collect::<Vec<_>>()))
                .eq(after
                    .modules()
                    .map(|module| (module.name(), module.depends().collect::<Vec<_>>())));
        if !is_same {
            *lock(&self.state) = State::new(after, began);
        }
        Ok(!is_same)
    }

    /// The series of Odoo: `18.0`.
    #[getter]
    fn version(&self) -> &'static str {
        self.snapshot().version().series()
    }

    /// The oldest Python that runs this Odoo.
    #[getter]
    fn python(&self) -> (u8, u8) {
        if self.snapshot().version() >= Version::V20 {
            (3, 12)
        } else {
            (3, 10)
        }
    }

    fn module_names(&self) -> Vec<String> {
        let snapshot = self.snapshot();
        let names = snapshot.modules().map(|module| module.name().to_owned());
        names.collect()
    }

    /// What a repeated run asks: the fingerprints of all modules that it can meet, and which of
    /// the modules are checked.
    fn fingerprints(&self, python: Python<'_>) -> HashMap<String, (String, bool)> {
        python.detach(|| self.find_fingerprints());
        let found = lock(&self.state).fingerprints.clone();
        let with_check = |(name, fingerprint): (String, String)| {
            let is_checked = self.is_checked(&name);
            (name, (fingerprint, is_checked))
        };
        found.into_iter().map(with_check).collect()
    }

    /// The names that modules add to `odoo.fields`.
    fn field_classes(&self) -> Vec<String> {
        lock(&self.state).field_classes.clone()
    }

    /// The module of Odoo that a module of Python belongs to.
    fn module_of(&self, name: &str) -> Option<String> {
        let module = name.strip_prefix("odoo.addons.")?.split('.').next()?;
        let snapshot = self.snapshot();
        snapshot.module(module).map(|found| found.name().to_owned())
    }

    /// Whether messages about the module are for the user: it is in one of the directories or was
    /// named in the command.
    fn is_checked(&self, module: &str) -> bool {
        self.asked.iter().any(|name| name == module)
            || self.snapshot().module(module).is_some_and(|module| {
                let parent = Path::new(module.path()).parent();
                let parent = parent.and_then(|parent| fs::canonicalize(parent).ok());
                parent.is_some_and(|parent| self.addons.contains(&parent))
            })
    }

    /// The packages whose classes the files of a module see.
    fn packages(&self, module: &str) -> Vec<String> {
        let snapshot = self.snapshot();
        let Some(found) = snapshot.module(module) else {
            return Vec::new();
        };
        let mut depends: Vec<_> = found.depends().collect();
        if depends.is_empty() && module != "base" {
            depends.push("base");
        }
        depends
            .into_iter()
            .filter(|name| snapshot.module(name).is_some())
            .map(|name| format!("odoo.addons.{name}"))
            .collect()
    }

    /// The files of a module with classes of models: Odoo may load them although the package of the
    /// module does not import them.
    fn model_files(&self, module: &str) -> BTreeSet<String> {
        let snapshot = self.snapshot();
        let classes = snapshot.module(module).into_iter();
        let classes = classes.flat_map(|module| module.definitions());
        classes
            .filter_map(|class| class.qualified_name().rsplit_once('.'))
            .map(|(file, _)| file.to_owned())
            .collect()
    }

    /// Changes when mypy has to look at the files of the module again.
    fn fingerprint(&self, module: &str) -> String {
        self.find_fingerprints();
        if let Some(known) = lock(&self.state).fingerprints.get(module) {
            return known.clone();
        }
        let found = self.new_fingerprint(module);
        let mut state = lock(&self.state);
        state.fingerprints.insert(module.to_owned(), found.clone());
        found
    }

    /// The model that a class builds or extends.
    fn model_of(&self, class: &str) -> Option<String> {
        let snapshot = self.snapshot();
        let class = snapshot.definition_of(class)?;
        model_name(&class).map(str::to_owned)
    }

    /// The bases that Odoo gives to a class of a model, the class first.
    fn bases(&self, class: &str) -> Option<Records> {
        let snapshot = self.snapshot();
        let class = snapshot.definition_of(class)?;
        let view = self.view(class.module()?.name())?;
        let model = view.model(model_name(&class)?).found()?;
        let order = model.linearization_after(&class)?;
        let classes = names(order.classes.iter().map(om_struct::Definition::get));
        let mut extra = extra_fields(&model, &classes);
        extra.extend(written_fields(&model, class.qualified_name()));
        Some(Records {
            extra,
            classes,
            is_whole: true,
        })
    }

    /// The classes of a model as a module sees them.
    fn records(&self, module: &str, model: &str) -> Option<Records> {
        let view = self.view(module)?;
        let model = view.model(model).found()?;
        let classes = names(model.linearization());
        let extra = extra_fields(&model, &classes);
        let own = classes.first().and_then(|first| self.bases(first));
        let is_whole = own.is_some_and(|own| {
            own.classes == classes && extra.iter().all(|name| own.extra.contains(name))
        });
        Some(Records {
            classes,
            is_whole,
            extra,
        })
    }

    /// The type of a field.
    pub(crate) fn field(&self, module: &str, model: &str, name: &str) -> Option<FieldType> {
        let view = self.view(module)?;
        let field = view.model(model).found()?.field(name).found()?;
        Some(FieldType::new(&field, self.snapshot().version()))
    }

    /// The names of the fields of a model.
    fn field_names(&self, module: &str, model: &str) -> Vec<String> {
        let view = self.view(module);
        let model = view.as_ref().and_then(|view| view.model(model).found());
        model.map_or_else(Vec::new, |model| {
            model
                .fields()
                .map(|field| field.name().to_owned())
                .collect()
        })
    }

    /// The field at the end of a path and what is wrong with the path.
    pub(crate) fn path(
        &self,
        module: &str,
        model: &str,
        path: &str,
    ) -> (Option<FieldType>, Option<String>) {
        let view = self.view(module);
        let start = view
            .as_ref()
            .and_then(|view| Some((view, view.model(model).found()?)));
        match start.map(|(view, model)| walk(self, view, model, path)) {
            Some(Walk::Field(field)) => (
                Some(FieldType::new(&field, self.snapshot().version())),
                None,
            ),
            Some(Walk::Missing(message)) => (None, Some(message)),
            _ => (None, None),
        }
    }

    /// Why a file cannot use a model, unless it asks whether the model is there.
    pub(crate) fn model_error(&self, module: &str, model: &str, path: &str) -> Option<Complaint> {
        let complaint = self.missing_model(module, model)?;
        if self.is_asked(path, model) {
            return None;
        }
        let whole = self.whole_view();
        let is_expected = if let Some(found) = whole.model(model).found() {
            let mut owners = found.declared_by();
            owners.any(|one| self.asks_for_module(path, one.name()))
        } else {
            let names: Vec<_> = whole.models().map(|other| other.name()).collect();
            self.may_be_of_absent(path, model, names.into_iter())
        };
        (!is_expected).then_some(complaint)
    }

    /// The fields that a class writes.
    fn class_fields(&self, class: &str) -> Vec<String> {
        let snapshot = self.snapshot();
        let Some(found) = snapshot.definition_of(class) else {
            return Vec::new();
        };
        let mut fields = fields_of(&found);
        let view = found.module().and_then(|module| self.view(module.name()));
        let model = model_name(&found);
        if let Some((view, model)) = view.as_ref().zip(model)
            && let Some(model) = view.model(model).found()
        {
            fields.extend(written_fields(&model, class));
        }
        fields
    }

    /// Why records surely have no such attribute, unless the file asks whether they have.
    fn attribute_error(&self, module: &str, model: &str, name: &str, path: &str) -> Option<String> {
        let view = self.view(module)?;
        let found = view.model(model).found()?;
        if !matches!(found.member(name), Lookup::Absent) || self.is_expected(path, model, name) {
            return None;
        }
        if self.has_field(&found, name) {
            return None;
        }
        let mut names: Vec<_> = found.fields().map(|field| field.name()).collect();
        names.extend(found.methods().map(|method| method.name()));
        let hint = hint(name, names.into_iter());
        Some(format!(
            "Odoo model \"{model}\" has no attribute \"{name}\"{hint}"
        ))
    }

    /// What the columns of `_read_group` hold, for each group and aggregate, and what is wrong
    /// with them. No type means that only code knows it.
    pub(crate) fn group(
        &self,
        module: &str,
        model: &str,
        columns: Vec<String>,
    ) -> Vec<(&'static str, Option<FieldType>, Option<Complaint>)> {
        let column = |column: String| {
            let (path, function) = match column.split_once(':') {
                Some((path, function)) => (path, Some(function)),
                None => (column.as_str(), None),
            };
            if path == "__count" {
                return ("int", None, None);
            }
            let (field, error) = self.path(module, model, path);
            let kind = match function {
                Some("recordset") if path == "id" => "self",
                function => orm::group_value(function),
            };
            let error = error.map(|message| ("odoo-field", message));
            let error = error.or_else(|| {
                let unknown = function.filter(|name| !orm::is_group_function(name))?;
                let message = format!("_read_group has no function \"{unknown}\"");
                Some(("odoo-value", message))
            });
            (kind, field, error)
        };
        columns.into_iter().map(column).collect()
    }

    /// What is wrong with the texts that a file sets a selection to or compares it with.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the place away")]
    fn key_errors(&self, module: &str, model: &str, path: &str, spot: Spot) -> Vec<String> {
        let source = self.source(path);
        let name = &spot.2;
        let texts = source.keys.get(&spot).into_iter().flatten();
        let others = if source.compared.contains(&spot) {
            self.other_keys(model, name)
        } else {
            Vec::new()
        };
        texts
            .filter(|key| !others.contains(key))
            .filter_map(|key| self.key_error(module, model, name, key))
            .collect()
    }

    /// Checks what a method of records gets. The place is a module and a file of it.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the names away")]
    fn check_call(
        &self,
        place: (String, String),
        model: &str,
        method: &str,
        given: Given,
    ) -> Checked {
        self.checked(&place.0, &place.1, |call| call.check(model, method, &given))
    }

    /// Checks the values for new records of a model.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the names away")]
    fn check_values(&self, place: (String, String), model: &str, span: Span) -> Checked {
        self.checked(&place.0, &place.1, |call| {
            if let Some(id) = call.written.at(span) {
                call.values(model, id, call.written.moment(id));
            }
        })
    }

    /// Checks `record["name"] = value`.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the names away")]
    fn check_item(
        &self,
        place: (String, String),
        model: &str,
        name: &str,
        span: Span,
    ) -> Option<Checked> {
        let field = self.field(&place.0, model, name)?;
        Some(self.checked(&place.0, &place.1, |call| {
            if let Some(id) = call.written.at(span) {
                call.field_value(model, (name, field), id, call.written.moment(id));
            }
        }))
    }

    /// Checks the records in `record.name = value`; gives the place of the value too.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the names away")]
    fn check_assigned(
        &self,
        place: (String, String),
        field: &FieldType,
        spot: Spot,
    ) -> Option<(Span, Checked)> {
        let written = self.written(&place.1);
        let value = *written.set.get(&spot)?;
        let checked = self.checked(&place.0, &place.1, |call| {
            call.related(field, value, call.written.moment(value));
        });
        Some((written.node(value).span, checked))
    }

    /// Whether a file puts something under the key into any dict, and whether the dict in the
    /// variable at the place gets keys that only running code knows.
    fn is_key_written(&self, path: &str, key: &str, line: usize, column: usize) -> (bool, bool) {
        let written = self.written(path);
        let variable = written.variable_at((line, column));
        let is_refilled = variable.is_some_and(|one| one.is_refilled);
        (written.keys.contains(key), is_refilled)
    }

    /// The places of all values that the dict in the variable at a place ever holds under a key.
    /// With them comes whether the key is surely there.
    fn kept(&self, path: &str, key: &str, line: usize, column: usize) -> (bool, Vec<Span>) {
        let found = self.written(path).kept((line, column), key);
        (found.is_sure, found.values)
    }

    /// The assignments in the methods of a class that mypy has to read in another way: the place,
    /// whether the variable may hold anything, and the parts that stand for other types.
    fn opened(&self, path: &str, class: &str, end: usize) -> Vec<OpenedParts> {
        let source = self.source(path);
        let found = source.opened.get(&(class.to_owned(), end));
        let found = found.into_iter().flatten().cloned();
        found
            .map(|one| (one.statement, one.is_open, one.parts))
            .collect()
    }

    /// Whether a file sets the attribute to a text that Odoo reads as a number: `"5"`.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the place away")]
    fn is_set_to_number(&self, path: &str, spot: Spot) -> bool {
        let source = self.source(path);
        source.keys.get(&spot).is_some_and(|texts| {
            !texts.is_empty() && texts.iter().all(|text| text.trim().parse::<f64>().is_ok())
        })
    }

    /// Where a file takes the id for that of a new record: `record.id.origin`, and where it sets
    /// attributes to texts or compares them with texts.
    fn spots(&self, path: &str) -> (HashSet<Spot>, HashSet<Spot>) {
        let source = self.source(path);
        let texts = source.keys.iter().filter(|(_, texts)| !texts.is_empty());
        let texts = texts.map(|(spot, _)| spot.clone()).collect();
        (source.new_ids.clone(), texts)
    }

    /// Names with types that Odoo puts on a class of its own.
    #[staticmethod]
    fn attributes(class: &str) -> Vec<(&'static str, &'static str)> {
        orm::attributes(class).to_vec()
    }

    /// Names of decorators and of functions that make them.
    #[staticmethod]
    fn decorators() -> (Vec<&'static str>, Vec<&'static str>) {
        (orm::DECORATORS.to_vec(), orm::DECORATOR_MAKERS.to_vec())
    }

    /// Why a model surely has no such field, unless the file asks whether it has.
    pub(crate) fn field_error(
        &self,
        module: &str,
        model: &str,
        name: &str,
        path: &str,
    ) -> Option<String> {
        let view = self.view(module)?;
        let found = view.model(model).found()?;
        if self.has_field(&found, name)
            || self.is_expected(path, model, name)
            || self.is_taken_out(&found, name)
        {
            return None;
        }
        Some(no_field(&found, name))
    }

    /// Why ids of one model cannot stand for records of another one.
    pub(crate) fn ids_error(&self, module: &str, wanted: &str, owner: &str) -> Option<String> {
        let view = self.view(module)?;
        let has_own_ids = |name| {
            let found = view.model(name).found();
            found.is_some_and(|model| model.kind() != ModelKind::Abstract && !is_sql_view(&model))
        };
        // All actions take their numbers from one sequence.
        let is_action = wanted == "ir.actions.actions" && owner.starts_with("ir.actions.");
        let is_wrong = wanted != owner && !is_action && has_own_ids(wanted) && has_own_ids(owner);
        is_wrong.then(|| format!("Records of \"{wanted}\" are wanted here, not ids of \"{owner}\""))
    }

    /// The model of the record with an XML id, and whether the module always comes with it.
    fn record_model(&self, module: &str, id: &str) -> Option<(String, bool)> {
        let (owner, model) = self.record(id)?;
        Some((model, self.sees(module, &owner)))
    }

    /// Why `env.ref` cannot find a record. A call that is not sure of the record may name one of a
    /// module that is not among the dependencies.
    fn reference_error(
        &self,
        place: (String, String),
        id: &str,
        is_sure: bool,
    ) -> Option<Complaint> {
        let (module, path) = place;
        let owner = id.split('.').next().unwrap_or_default();
        if !is_sure && !self.sees(&module, owner) {
            return None;
        }
        self.record_error(&module, clean_id(id), "", &path)
    }

    /// Whether a file asks for a model, a field or a module that no source has: then it also
    /// serves modules that are not here.
    fn asks_for_strange(&self, path: &str) -> bool {
        let whole = self.whole_view();
        let snapshot = self.snapshot();
        let source = self.source(path);
        let names = source.asked.iter().chain(&source.modules);
        names.filter(|name| !name.is_empty()).any(|name| {
            whole.model(name).found().is_none()
                && snapshot.module(name).is_none()
                && !whole
                    .models()
                    .any(|model| model.field(name).found().is_some())
        })
    }

    /// Whether a file asks if something with this name is there.
    /// The full names of the classes that Odoo may join with the controllers of a module.
    fn controllers(&self, module: &str) -> Vec<String> {
        let found = self.controllers_below(module).into_iter();
        found.map(|class| class.name).collect()
    }

    /// The names of `super()` that may be absent; nothing when any of them may.
    fn optional_parents(&self, module: &str, path: &str) -> Option<BTreeSet<String>> {
        (!self.is_partial(module)).then(|| self.source(path).parents.clone())
    }

    fn is_asked(&self, path: &str, name: &str) -> bool {
        self.source(path).asked.contains(name)
    }

    /// What is wrong in the data files of a module.
    fn check_data(&self, module: &str) -> Vec<DataFinding> {
        let snapshot = self.snapshot();
        snapshot.module(module).map_or_else(Vec::new, |found| {
            xml::check(self, module, Path::new(found.path()))
        })
    }

    /// What is wrong with the names that a class writes as texts.
    fn check_class(&self, class: &str) -> Vec<Finding> {
        let snapshot = self.snapshot();
        let parts = snapshot.definition_of(class).and_then(|class| {
            let module = class.module()?.name();
            Some((class, module, self.view(module)?, model_name(&class)?))
        });
        let Some((class, module, view, model)) = parts else {
            return Vec::new();
        };
        let Some(model) = view.model(model).found() else {
            return Vec::new();
        };
        let check = Check {
            core: self,
            view: &view,
            module,
            model,
            class,
            found: Vec::new(),
        };
        check.run()
    }

    /// The keys of a row of `read` and the types of what they hold.
    fn row(
        &self,
        module: &str,
        model: &str,
        names: Vec<String>,
        load: &str,
    ) -> Vec<(String, Vec<&'static str>)> {
        let others = names.into_iter().filter(|name| name != "id");
        let read = |name: String| {
            let field = self.path(module, model, &name).0;
            (name, field.map_or(vec!["any"], |field| field.read(load)))
        };
        iter::once(("id".to_owned(), vec!["int"]))
            .chain(others.map(read))
            .collect()
    }

    /// What is wrong with the types of the value that a term of a domain compares a field with.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the names away")]
    fn compared_error(
        &self,
        place: (String, String, String),
        term: (String, String),
        kinds: Kinds,
    ) -> Option<String> {
        let (module, model, method) = place;
        let view = self.view(&module)?;
        let place = Place {
            core: self,
            view: &view,
            is_search: method != "filtered_domain",
        };
        let model = view.model(&model).found()?;
        place.check_kinds(model, (&term.0, &term.1), &kinds)
    }

    /// Names of Odoo that mean the same.
    #[staticmethod]
    fn names(meaning: &str) -> Vec<&'static str> {
        orm::names(meaning).to_vec()
    }

    /// The types of the values that a method takes.
    #[staticmethod]
    fn values_for(method: &str) -> Vec<&'static str> {
        orm::values_for(method).to_vec()
    }

    /// Which part of the plugin answers a question of mypy about a full name.
    fn hook(&self, question: &str, name: &str) -> Option<Hook> {
        hooks::hook(question, name, |class| self.model_of(class))
    }
}
