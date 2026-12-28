// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The questions of the plugin.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::num::NonZero;
use std::os::unix::fs::MetadataExt;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use om_struct::{
    DefinitionRef, Gap, Lookup, MemberContent, ModelKind, ModelRef, Project, Snapshot, Value,
    Version, View,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::check::{Check, Finding, model_name};
use crate::domain::{Place, wrong_key};
use crate::field::FieldType;
use crate::layout::{Laid, lay_out};
use crate::names::{Walk, hint, no_field, walk};
use crate::orm;
use crate::source::{Source, Spot};

/// A message with its error code.
type Complaint = (&'static str, String);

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
    field_classes: Vec<String>,
    /// The names that classes in directories of tests give to models; read when asked for.
    test_models: Option<Arc<HashSet<String>>>,
    /// Found when asked for.
    provided: Option<Arc<Provided>>,
    fingerprints: HashMap<String, String>,
    view_fingerprints: HashMap<String, Option<u64>>,
    /// The keys that methods of a class take out of values, by the full name of the class.
    taken_out: Option<Arc<HashMap<String, BTreeSet<String>>>>,
}

/// What models give to the abstract models that they take in.
#[derive(Default)]
struct Provided {
    /// The abstract models behind each name of a member.
    names: HashMap<String, BTreeSet<String>>,
    /// Abstract models that something unreadable takes in: it may give them any name.
    vague: BTreeSet<String>,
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
            snapshot,
            views: HashMap::new(),
            sources: HashMap::new(),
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

    fn snapshot(&self) -> Snapshot {
        lock(&self.state).snapshot.clone()
    }

    /// The models that a module sees; no name stands for a file outside of modules, which sees
    /// everything.
    fn view(&self, module: &str) -> Option<View> {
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
    fn whole_view(&self) -> View {
        let mut state = lock(&self.state);
        if let Some(Some(view)) = state.views.get("") {
            return view.clone();
        }
        let view = state.snapshot.view_all();
        state.views.insert(String::new(), Some(view.clone()));
        view
    }

    fn source(&self, path: &str) -> Arc<Source> {
        let path = PathBuf::from(path);
        let mut state = lock(&self.state);
        let source = state.sources.entry(path).or_insert_with_key(|path| {
            let text = fs::read_to_string(path).unwrap_or_default();
            Arc::new(Source::new(&text))
        });
        Arc::clone(source)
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
        model
            .linearization()
            .filter(|class| class.members().any(|member| member.name() == name))
            .filter_map(|class| class.module())
            .any(|module| self.is_asked(path, module.name()))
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
        let has = |found: &BTreeSet<String>| found.contains(mixin);
        has(&provided.vague) || provided.names.get(name).is_some_and(has)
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
        provided.vague.hash(hasher);
        if let Some(view) = self.view(module.name()) {
            let taken_out = self.taken_out();
            let classes = view.models().flat_map(|model| model.linearization());
            for keys in classes.filter_map(|class| taken_out.get(class.qualified_name())) {
                keys.hash(hasher);
            }
        }
        let mut found = BTreeSet::new();
        let mut asked = BTreeSet::new();
        for file in python_files(Path::new(module.path()).to_owned()) {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let source = Source::new(&text);
            found.extend(words(&text));
            asked.extend(source.asked.iter().filter(|name| !name.is_empty()).cloned());
            lock(&self.state).sources.insert(file, Arc::new(source));
        }
        for name in asked {
            self.view_fingerprint(&name).hash(hasher);
        }
        for word in found {
            let mixins = provided.names.get(&word);
            let model = whole.model(&word).found();
            let is_in_tests = test_models.contains(&word);
            if mixins.is_some() || model.is_some() || is_in_tests {
                (&word, mixins, is_in_tests).hash(hasher);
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
        let found = self.view(module).map(|view| view.fingerprint());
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

    /// Whether a method of the model that takes values takes the key out of them.
    fn is_taken_out(&self, model: &ModelRef<'_>, key: &str) -> bool {
        let taken_out = self.taken_out();
        model.linearization().any(|class| {
            taken_out
                .get(class.qualified_name())
                .is_some_and(|keys| keys.contains(key))
        })
    }

    /// Why a module cannot use a model.
    pub(crate) fn missing_model(&self, module: &str, model: &str) -> Option<Complaint> {
        let view = self.view(module)?;
        if !matches!(view.model(model), Lookup::Absent) && !only_extended(&view, model) {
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
        let mut names: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for taker in takers.iter().flatten() {
            if taker.is_vague {
                let mixins = taker.mixins.iter().map(|name| (*name).to_owned());
                found.vague.extend(mixins);
            }
            for class in &taker.classes {
                let known = classes.entry(class.qualified_name());
                let (_, mixins) = known.or_insert_with(|| (class, BTreeSet::new()));
                mixins.extend(&taker.mixins);
            }
            for name in &taker.unwritten {
                names.entry(name).or_default().extend(&taker.mixins);
            }
        }
        for (class, mixins) in classes.values() {
            for member in class.members() {
                names.entry(member.name()).or_default().extend(mixins);
            }
        }
        let owned = |(name, mixins): (&str, BTreeSet<&str>)| {
            let mixins = mixins.into_iter().map(str::to_owned).collect();
            (name.to_owned(), mixins)
        };
        found.names = names.into_iter().map(owned).collect();
        found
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
    let mut found = Vec::new();
    let mut directories = vec![directory];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
            let is_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_directory && !is_hidden {
                directories.push(path);
            } else if path.extension().is_some_and(|end| end == "py") {
                found.push(path);
            }
        }
    }
    found
}

/// The names in a text, with dots and without.
fn words(text: &str) -> HashSet<String> {
    let is_part = |part: char| part.is_alphanumeric() || part == '_' || part == '.';
    let words: HashSet<_> = text.split(|part| !is_part(part)).collect();
    let parts: HashSet<_> = words.iter().flat_map(|word| word.split('.')).collect();
    words.union(&parts).map(|word| (*word).to_owned()).collect()
}

/// Does the same with every item on all cores; the results are in the order of the items.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    let size = items.len().div_ceil(cores).max(1);
    let work = &work;
    thread::scope(|scope| {
        let parts = items.chunks(size);
        let started: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(work).collect::<Vec<_>>()))
            .collect();
        let ended = started.into_iter().map(|one| match one.join() {
            Ok(results) => results,
            Err(panic) => resume_unwind(panic),
        });
        ended.flatten().collect()
    })
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs().cast_signed())
}

/// The classes that modules put into `odoo.fields`: `fields.Serialized = Serialized`.
fn field_classes(snapshot: &Snapshot) -> Vec<String> {
    let files = snapshot.modules().flat_map(|module| {
        ["fields.py", "models/fields.py"].map(|file| Path::new(module.path()).join(file))
    });
    let mut found = Vec::new();
    for text in files.filter_map(|file| fs::read_to_string(file).ok()) {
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
            let names = text.lines().filter_map(|line| {
                let value = line.trim_start().strip_prefix("_name = ")?;
                let quote = value.chars().next()?;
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
    let mut methods = BTreeMap::new();
    for class in whole.models().flat_map(|model| model.linearization()) {
        for member in class.members() {
            if matches!(member.name(), "create" | "write" | "copy" | "new")
                && let Some(extent) = member.extent()
            {
                methods.insert((class.qualified_name(), member.name()), extent);
            }
        }
    }
    let methods: Vec<_> = methods.into_iter().collect();
    let keys = in_parallel(&methods, |(_, extent)| {
        let text = extent.text().unwrap_or_default();
        let keys = text.split(".pop(").skip(1).filter_map(|rest| {
            let quote = rest.chars().next()?;
            let is_text = matches!(quote, '"' | '\'');
            is_text.then(|| rest.get(1..)?.split(quote).next())?
        });
        keys.map(str::to_owned).collect::<Vec<_>>()
    });
    let mut found: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (((class, _), _), keys) in methods.into_iter().zip(keys) {
        if !keys.is_empty() {
            found.entry(class.to_owned()).or_default().extend(keys);
        }
    }
    found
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
        lay_out(&self.snapshot(), &self.odoo, &self.addons, &root)
    }

    /// Reads the sources again when this file is newer than what is known; tells whether the
    /// sources changed.
    fn refresh(&self, path: PathBuf) -> PyResult<bool> {
        let changed = fs::metadata(path).map_or(i64::MAX, |found| found.ctime());
        if changed < lock(&self.state).began {
            return Ok(false);
        }
        let began = now();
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
        Some(Records {
            extra: extra_fields(&model, &classes),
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
    fn field(&self, module: &str, model: &str, name: &str) -> Option<FieldType> {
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
    fn path(&self, module: &str, model: &str, path: &str) -> (Option<FieldType>, Option<String>) {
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
    fn model_error(&self, module: &str, model: &str, path: &str) -> Option<Complaint> {
        let complaint = self.missing_model(module, model)?;
        if self.is_asked(path, model) {
            return None;
        }
        let whole = self.whole_view();
        let is_module_asked = whole.model(model).found().is_some_and(|found| {
            found
                .declared_by()
                .any(|one| self.is_asked(path, one.name()))
        });
        (!is_module_asked).then_some(complaint)
    }

    /// The fields that a class writes.
    fn class_fields(&self, class: &str) -> Vec<String> {
        let snapshot = self.snapshot();
        let Some(class) = snapshot.definition_of(class) else {
            return Vec::new();
        };
        let fields = class
            .members()
            .filter(|one| matches!(one.content(), MemberContent::Field(_)));
        fields.map(|field| field.name().to_owned()).collect()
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
    fn group(
        &self,
        module: &str,
        model: &str,
        columns: Vec<String>,
    ) -> Vec<(&'static str, Option<FieldType>, Option<String>)> {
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
            (kind, field, error)
        };
        columns.into_iter().map(column).collect()
    }

    /// Why a selection has no such key.
    fn key_error(&self, module: &str, model: &str, name: &str, key: &str) -> Option<String> {
        let keys = self.field(module, model, name)?.keys?;
        if keys.is_empty() || key.is_empty() || keys.iter().any(|known| known == key) {
            return None;
        }
        Some(wrong_key(name, &keys, key))
    }

    /// What is wrong with the texts that a file sets a selection to or compares it with.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the place away")]
    fn key_errors(&self, module: &str, model: &str, path: &str, spot: Spot) -> Vec<String> {
        let source = self.source(path);
        let name = &spot.2;
        let texts = source.keys.get(&spot).into_iter().flatten();
        texts
            .filter_map(|key| self.key_error(module, model, name, key))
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
    fn field_error(&self, module: &str, model: &str, name: &str, path: &str) -> Option<String> {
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

    /// Whether a file asks if something with this name is there.
    fn is_asked(&self, path: &str, name: &str) -> bool {
        self.source(path).asked.contains(name)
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

    /// What is wrong with the terms of a domain: tuples of a path, an operator and a value.
    #[expect(clippy::needless_pass_by_value, reason = "Python gives the terms away")]
    fn check_domain(
        &self,
        module: &str,
        model: &str,
        method: &str,
        terms: Vec<Bound<'_, PyAny>>,
    ) -> Vec<String> {
        let terms: Vec<_> = terms.iter().map(to_value).collect();
        let view = self.view(module);
        let model = view.as_ref().and_then(|view| view.model(model).found());
        match (view.as_ref(), model) {
            (Some(view), Some(model)) => {
                let place = Place {
                    core: self,
                    view,
                    is_search: method != "filtered_domain",
                };
                place.check(model, &terms)
            }
            _ => Vec::new(),
        }
    }

    /// What a method of the ORM gives when Odoo does not annotate it.
    #[staticmethod]
    fn result_of(method: &str) -> Option<&'static str> {
        orm::result_of(method)
    }

    /// What an attribute of a class of Odoo reads as in place of the declared type.
    #[staticmethod]
    fn reading(class: &str, attribute: &str) -> Option<&'static str> {
        orm::reading(class, attribute)
    }

    /// The model of the records behind an attribute of the environment.
    #[staticmethod]
    fn environment_model(attribute: &str) -> Option<&'static str> {
        orm::environment_model(attribute)
    }
}

/// A literal of Python; anything else is a computed value.
fn to_value(object: &Bound<'_, PyAny>) -> Value {
    let items = |object: &Bound<'_, PyAny>| -> Vec<Value> {
        let items = object.try_iter().into_iter().flatten();
        items.flatten().map(|item| to_value(&item)).collect()
    };
    if object.is_none() {
        Value::None
    } else if let Ok(flag) = object.extract::<bool>() {
        Value::Bool(flag)
    } else if let Ok(number) = object.extract::<i64>() {
        Value::Int(number)
    } else if let Ok(text) = object.extract::<String>() {
        Value::Str(text.into())
    } else if object.is_instance_of::<pyo3::types::PyTuple>() {
        Value::Tuple(items(object))
    } else if object.is_instance_of::<pyo3::types::PyList>() {
        Value::List(items(object))
    } else {
        Value::Computed("…".into())
    }
}
