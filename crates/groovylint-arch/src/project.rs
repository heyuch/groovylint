//! Project index and resolved dependency graph.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use groovylint_core::Span;

use crate::facts::{
    ClassFact, ClassId, FactPlan, FileFacts, FileReferences, FileSymbols, ImportFact,
    ReferenceFact, ReferenceKind,
};

/// The nullness of a method's return paths, supplied by the analyzer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReturnNullness {
    /// Every return path is non-null.
    NonNull,
    /// At least one return path may be null.
    MaybeNull,
    /// At least one return path is definitely null.
    Null,
    /// The analysis had no usable information (external or dynamic value).
    Unknown,
}

/// A Gradle module (or a directory-derived module when no build file exists).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleFact {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub children: BTreeSet<String>,
}

/// A resolved or symbolic dependency edge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: ReferenceKind,
    pub span: Span,
    pub path: PathBuf,
}

/// A resolved project index.
#[derive(Clone, Debug, Default)]
pub struct Project {
    pub root: PathBuf,
    pub modules: BTreeMap<String, ModuleFact>,
    pub packages: BTreeSet<String>,
    /// All class declarations, keyed by identity. Duplicate FQNs in different
    /// modules remain separate here.
    pub class_ids: BTreeMap<ClassId, ClassFact>,
    /// Unique FQN view kept for compatibility with older rule code.
    pub classes: BTreeMap<String, ClassFact>,
    /// FQNs that occur in more than one module; callers must use `class_by_id`.
    pub ambiguous_classes: BTreeSet<String>,
    pub edges: Vec<Edge>,
    pub files: BTreeMap<PathBuf, FileFacts>,
    /// Per-method return nullness, keyed by `MethodFact::id()`.
    ///
    /// Built by the caller from the nullness analyzer; absent entries fall back
    /// to the literal `return null` facts.
    pub method_return_nullness: BTreeMap<String, ReturnNullness>,
    /// Package to module, resolved once: a package is looked up for every edge a
    /// `self:` dependency is evaluated against, and finding it by scanning the
    /// classes made that a full pass over the project per edge.
    package_modules: BTreeMap<String, String>,
}

impl Project {
    /// Sets the per-method return nullness map.
    pub fn set_method_return_nullness(&mut self, values: BTreeMap<String, ReturnNullness>) {
        self.method_return_nullness = values;
    }

    /// Builds an index from already-extracted file facts.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn new(root: &Path, files: Vec<FileFacts>) -> Self {
        let symbols = files.iter().map(FileFacts::symbols).collect();
        let references = files.iter().map(FileFacts::reference_facts).collect();
        Self::from_parts(root, symbols, references)
    }

    /// Builds an index from all declaration symbols plus a possibly smaller set
    /// of reference facts (the changed-files fast path).
    #[must_use]
    pub fn from_parts(
        root: &Path,
        symbols: Vec<FileSymbols>,
        references: Vec<FileReferences>,
    ) -> Self {
        let mut references: BTreeMap<PathBuf, Vec<ReferenceFact>> = references
            .into_iter()
            .map(|file| (file.path, file.references))
            .collect();
        let files: Vec<FileFacts> = symbols
            .into_iter()
            .map(|symbols| FileFacts {
                path: symbols.path.clone(),
                module: symbols.module,
                package: symbols.package,
                plan: FactPlan::all(),
                imports: symbols.imports,
                classes: symbols.classes,
                references: references.remove(&symbols.path).unwrap_or_default(),
                locals: Vec::new(),
                collections: Vec::new(),
            })
            .collect();
        Self::from_files(root, files)
    }

    fn from_files(root: &Path, files: Vec<FileFacts>) -> Self {
        let mut project = Self {
            root: root.to_path_buf(),
            ..Self::default()
        };
        for file in &files {
            project.add_module(&file.module);
            for class in &file.classes {
                project.packages.insert(
                    class
                        .package
                        .clone()
                        .unwrap_or_else(|| "(default)".to_string()),
                );
                project.class_ids.insert(class.id(), class.clone());
                if project.ambiguous_classes.contains(&class.fqn) {
                    continue;
                }
                if project.classes.contains_key(&class.fqn) {
                    project.classes.remove(&class.fqn);
                    project.ambiguous_classes.insert(class.fqn.clone());
                } else {
                    project.classes.insert(class.fqn.clone(), class.clone());
                }
            }
        }
        for class in project.classes.values() {
            let package = class
                .package
                .clone()
                .unwrap_or_else(|| "(default)".to_string());
            project
                .package_modules
                .entry(package)
                .or_insert_with(|| class.module.clone());
        }
        for file in &files {
            // Imports bind names; they are not dependencies. Every use of an imported
            // name is already a reference from the class that writes it, so adding an
            // import edge per class in the file both duplicated those dependencies and
            // invented ones for classes that never use the name. An unused import is
            // UnusedImport's job, not an architecture dependency.
            //
            // A static import binds a member, and member uses are not references, so
            // the file keeps a single edge for it: the file does depend on the class,
            // and losing that would hide real violations.
            for import in &file.imports {
                if !import.is_static {
                    continue;
                }
                let Some(class) = file.classes.first() else {
                    continue;
                };
                project.edges.push(Edge {
                    from: class.fqn.clone(),
                    to: import.path.clone(),
                    kind: ReferenceKind::Import,
                    span: import.span,
                    path: file.path.clone(),
                });
            }
            for reference in &file.references {
                let Some(class) = project
                    .class_ids
                    .get(&ClassId::new(file.module.clone(), reference.from.clone()))
                else {
                    continue;
                };
                let resolved = resolve_type(
                    &reference.to,
                    class.package.as_deref(),
                    &file.imports,
                    &project.classes,
                );
                if let Some(package) = package_of(&resolved) {
                    project.packages.insert(package);
                }
                let from = project.class_node_for(class);
                let to = if project.classes.contains_key(&resolved) {
                    resolved.clone()
                } else {
                    resolved
                };
                project.edges.push(Edge {
                    from,
                    to,
                    kind: reference.kind,
                    span: reference.span,
                    path: file.path.clone(),
                });
            }
        }
        project.deduplicate_edges();
        project.resolve_annotation_names(&files);
        project.files = files
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect();
        project
    }

    /// Collapses edges that describe the same dependency at the same place.
    ///
    /// The edge table is the single source of truth: findings, and any later graph
    /// export, read this one list. Deduplicating in the reporter instead left the
    /// table holding the same dependency twice.
    fn deduplicate_edges(&mut self) {
        self.edges.sort_by(|left, right| {
            left.from
                .cmp(&right.from)
                .then_with(|| left.to.cmp(&right.to))
                .then_with(|| left.path.cmp(&right.path))
                .then_with(|| left.span.start.cmp(&right.span.start))
                .then_with(|| left.span.end.cmp(&right.span.end))
                .then_with(|| edge_kind_rank(left.kind).cmp(&edge_kind_rank(right.kind)))
        });
        self.edges.dedup_by(|left, right| {
            left.from == right.from
                && left.to == right.to
                && left.path == right.path
                && left.span == right.span
        });
    }

    /// Fills in the fully qualified name of every annotation whose simple name the
    /// file's imports can resolve.
    fn resolve_annotation_names(&mut self, files: &[FileFacts]) {
        let imports: BTreeMap<&Path, &[ImportFact]> = files
            .iter()
            .map(|file| (file.path.as_path(), file.imports.as_slice()))
            .collect();
        let packages: BTreeMap<&Path, Option<&str>> = files
            .iter()
            .map(|file| (file.path.as_path(), file.package.as_deref()))
            .collect();
        let mut resolved: BTreeMap<String, BTreeMap<String, Option<String>>> = BTreeMap::new();
        for file in files {
            let file_imports = imports.get(file.path.as_path()).copied().unwrap_or(&[]);
            let package = packages.get(file.path.as_path()).copied().flatten();
            for class in &file.classes {
                let mut names = BTreeMap::new();
                for annotation in class
                    .annotations
                    .iter()
                    .chain(class.methods.iter().flat_map(|method| &method.annotations))
                    .chain(class.fields.iter().flat_map(|field| &field.annotations))
                {
                    if names.contains_key(&annotation.name) {
                        continue;
                    }
                    let qualified =
                        resolve_annotation(&annotation.name, package, file_imports, &self.classes);
                    names.insert(annotation.name.clone(), qualified);
                }
                if !names.is_empty() {
                    resolved.insert(class.fqn.clone(), names);
                }
            }
        }
        for (fqn, names) in resolved {
            let Some(class) = self.classes.get_mut(&fqn) else {
                continue;
            };
            for annotation in &mut class.annotations {
                annotation.qualified = names.get(&annotation.name).cloned().flatten();
            }
            for method in &mut class.methods {
                for annotation in &mut method.annotations {
                    annotation.qualified = names.get(&annotation.name).cloned().flatten();
                }
            }
            for field in &mut class.fields {
                for annotation in &mut field.annotations {
                    annotation.qualified = names.get(&annotation.name).cloned().flatten();
                }
            }
        }
    }

    fn add_module(&mut self, id: &str) {
        if self.modules.contains_key(id) {
            return;
        }
        let parent = id.rsplit_once(':').map(|(parent, _)| parent.to_string());
        if let Some(parent) = &parent {
            self.add_module(parent);
            if let Some(module) = self.modules.get_mut(parent) {
                module.children.insert(id.to_string());
            }
        }
        let name = id.rsplit(':').next().unwrap_or(id).to_string();
        self.modules.insert(
            id.to_string(),
            ModuleFact {
                id: id.to_string(),
                name,
                parent,
                children: BTreeSet::new(),
            },
        );
    }

    /// Returns all declarations for an FQN, including same-named classes in
    /// different modules.
    pub fn classes_by_fqn<'a>(&'a self, fqn: &str) -> impl Iterator<Item = &'a ClassFact> {
        self.class_ids
            .iter()
            .filter(move |(id, _)| id.fqn == fqn)
            .map(|(_, class)| class)
    }

    /// Returns a class by identity, disambiguating duplicate FQNs.
    #[must_use]
    pub fn class_by_id(&self, id: &ClassId) -> Option<&ClassFact> {
        self.class_ids.get(id)
    }

    /// Returns the source path for a class identity.
    #[must_use]
    pub fn path_for_class_id(&self, id: &ClassId) -> Option<&Path> {
        self.files.values().find_map(|file| {
            (file.module == id.module && file.classes.iter().any(|class| class.fqn == id.fqn))
                .then_some(file.path.as_path())
        })
    }

    /// Returns the class's module id.
    #[must_use]
    pub fn class_module(&self, class: &str) -> Option<&str> {
        self.classes.get(class).map(|class| class.module.as_str())
    }

    /// Returns the class's package, or `(default)`.
    #[must_use]
    pub fn class_package(&self, class: &str) -> Option<&str> {
        self.classes
            .get(class)
            .map(|class| class.package.as_deref().unwrap_or("(default)"))
    }

    /// Returns the package of a symbolic or resolved type.
    #[must_use]
    pub fn package_of_type(&self, name: &str) -> String {
        package_of(name).unwrap_or_else(|| {
            if name.contains('.') {
                name.rsplit_once('.').map_or_else(
                    || "(default)".to_string(),
                    |(package, _)| package.to_string(),
                )
            } else {
                "(default)".to_string()
            }
        })
    }

    /// Returns module ids in stable order.
    #[must_use]
    pub fn module_ids(&self) -> Vec<String> {
        self.modules.keys().cloned().collect()
    }

    /// Returns classes in a module.
    #[must_use]
    pub fn classes_in_module<'a>(&'a self, module: &str) -> Vec<&'a ClassFact> {
        self.classes
            .values()
            .filter(|class| class.module == module)
            .collect()
    }
}

fn package_of(name: &str) -> Option<String> {
    if name.contains('.') && !name.starts_with("java.") {
        name.rsplit_once('.')
            .map(|(package, _)| package.to_string())
    } else if name.contains('.') {
        name.rsplit_once('.')
            .map(|(package, _)| package.to_string())
    } else {
        None
    }
}

/// Ordering for edges that differ only in why the name appeared: a member's declared
/// type is more specific than a placeholder import edge, so it sorts first and wins.
const fn edge_kind_rank(kind: ReferenceKind) -> u8 {
    match kind {
        ReferenceKind::Import => 1,
        _ => 0,
    }
}

/// Resolves an annotation's written name the way a type name is resolved.
fn resolve_annotation(
    written: &str,
    package: Option<&str>,
    imports: &[ImportFact],
    classes: &BTreeMap<String, ClassFact>,
) -> Option<String> {
    if written.contains('.') {
        return Some(written.to_string());
    }
    let resolved = resolve_type(written, package, imports, classes);
    (!resolved.is_empty()).then_some(resolved)
}

fn resolve_type(
    written: &str,
    package: Option<&str>,
    imports: &[ImportFact],
    classes: &BTreeMap<String, ClassFact>,
) -> String {
    let written = written.trim();
    if written.is_empty() {
        return String::new();
    }
    if classes.contains_key(written) {
        return written.to_string();
    }
    for import in imports {
        if import.is_static {
            continue;
        }
        if import.alias.as_deref() == Some(written) {
            return import.path.clone();
        }
        if import.path == written {
            return import.path.clone();
        }
        if import.path.ends_with(&format!(".{written}")) {
            return import.path.clone();
        }
    }
    if let Some(package) = package {
        let candidate = format!("{package}.{written}");
        if classes.contains_key(&candidate) {
            return candidate;
        }
    }
    for import in imports {
        if import.is_static || !import.path.ends_with(".*") {
            continue;
        }
        let candidate = format!("{}.{}", import.path.trim_end_matches(".*"), written);
        if classes.contains_key(&candidate) {
            return candidate;
        }
    }
    let java_lang = format!("java.lang.{written}");
    if classes.contains_key(&java_lang) || written.chars().next().is_some_and(char::is_uppercase) {
        return java_lang;
    }
    if written.contains('.') {
        return written.to_string();
    }
    package.map_or_else(
        || written.to_string(),
        |package| format!("{package}.{written}"),
    )
}

impl Project {
    /// Returns the first source path for a class.
    #[must_use]
    pub fn path_for_class(&self, class: &str) -> Option<&Path> {
        self.files.values().find_map(|file| {
            file.classes
                .iter()
                .any(|candidate| candidate.fqn == class)
                .then_some(file.path.as_path())
        })
    }

    /// Returns a module for a package declared by the project.
    #[must_use]
    pub fn package_module(&self, package: &str) -> Option<&str> {
        self.package_modules.get(package).map(String::as_str)
    }

    /// Resolves a written type name as seen from a class in the project.
    #[must_use]
    pub fn resolve_class(&self, written: &str, from: &str) -> Option<String> {
        let class = self.classes.get(from)?;
        let path = self.path_for_class(from)?;
        let file = self.files.get(path)?;
        let resolved = resolve_type(
            written,
            class.package.as_deref(),
            &file.imports,
            &self.classes,
        );
        self.classes.contains_key(&resolved).then_some(resolved)
    }

    /// Whether a class declares `name` as a `static final` field.
    #[must_use]
    pub fn is_static_final_field(&self, class: &str, name: &str) -> bool {
        self.classes.get(class).is_some_and(|class| {
            class.fields.iter().any(|field| {
                field.name == name
                    && field.modifiers.iter().any(|modifier| modifier == "static")
                    && field.modifiers.iter().any(|modifier| modifier == "final")
            })
        })
    }

    /// Resolves a bare identifier to the class that statically imports it.
    ///
    /// `import static a.b.Consts.NAME` and `import static a.b.Consts.*` are the two
    /// forms Groovy allows, and both mean the constant's owner is `a.b.Consts`.
    #[must_use]
    pub fn static_import_owner(&self, from: &str, name: &str) -> Option<String> {
        let path = self.path_for_class(from)?;
        let file = self.files.get(path)?;
        for import in &file.imports {
            if !import.is_static {
                continue;
            }
            if let Some(member) = import.path.rsplit_once('.').map(|(_, member)| member) {
                if import.path.ends_with(".*") {
                    let owner = import.path.trim_end_matches(".*").to_string();
                    if self.is_static_final_field(&owner, name) {
                        return Some(owner);
                    }
                    continue;
                }
                if member == name {
                    let owner = &import.path[..import.path.len() - member.len() - 1];
                    return Some(owner.to_string());
                }
            }
        }
        None
    }

    /// Walks the supertypes of a project class, nearest first.
    pub fn ancestors(&self, class: &str) -> Vec<String> {
        let mut ancestors = Vec::new();
        let mut current = class.to_string();
        let mut seen = BTreeSet::new();
        while seen.insert(current.clone()) {
            let Some(fact) = self.classes.get(&current) else {
                break;
            };
            let Some(extends) = fact.extends.clone() else {
                break;
            };
            let Some(resolved) = self.resolve_class(&extends, &current) else {
                break;
            };
            ancestors.push(resolved.clone());
            current = resolved;
        }
        ancestors
    }

    /// Returns a class fact by unique FQN or by a `ClassId::node_key` for an
    /// ambiguous FQN.
    #[must_use]
    pub fn class(&self, name: &str) -> Option<&ClassFact> {
        if let Some(id) = ClassId::from_node_key(name) {
            self.class_ids.get(&id)
        } else {
            self.classes.get(name)
        }
    }

    /// Node identity for a class: FQN when unique, module-qualified key when
    /// ambiguous.
    #[must_use]
    pub fn class_node_for(&self, class: &ClassFact) -> String {
        if self.ambiguous_classes.contains(&class.fqn) {
            class.id().node_key()
        } else {
            class.fqn.clone()
        }
    }
}
