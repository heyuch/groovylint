//! Project-wide declaration indexes shared by cross-file rules.
//!
//! Per-file rules cannot answer "does this project already declare that enum
//! constant?" or "is that method's parameter an `@I18nText` sink?" from one AST.
//! These indexes are built once per run from the declaration symbols of every
//! file in scope and handed to rules through
//! [`FileContext::project`](https://docs.rs/groovylint-rules) — see
//! `docs/PROJECT-RULES.md` for the pipeline that builds them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use groovylint_syntax::ast::ClassKind;

use serde::{Deserialize, Serialize};

use crate::facts::{AnnotationFact, ClassFact, FieldFact, FileSymbols, MethodFact};
use crate::visibility::EnumVisibility;

/// The annotation that marks internationalized text.
pub const I18N_TEXT_ANNOTATION: &str = "I18nText";

/// Class declarations and inheritance across the project.
///
/// Only ancestors matter: a rule checking `@Override` asks "does any supertype
/// declare a method with this name and these parameter types?". Supertypes are
/// stored as resolved FQNs; names written in source are resolved while the index
/// is built, because only then are the declaring file's imports available.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TypeIndex {
    classes: BTreeMap<String, TypeEntry>,
}

impl TypeIndex {
    /// Inserts every class of `file`, resolving its supertypes to FQNs.
    ///
    /// A supertype that is not found in the project is dropped: the rule then
    /// cannot see the inherited method and stays silent (a library supertype has
    /// no declaration to read).
    pub fn insert_file(&mut self, file: &FileSymbols, paths: &crate::paths::PathIndex) {
        for class in &file.classes {
            let supertypes = class
                .extends
                .iter()
                .chain(&class.implements)
                .filter_map(|written| resolve_type(written, file, paths))
                .collect();
            let methods = class
                .methods
                .iter()
                .map(|method| TypeMethod {
                    name: method.name.clone(),
                    parameter_types: method.parameter_types.clone(),
                    is_private: method
                        .modifiers
                        .iter()
                        .any(|modifier| modifier == "private"),
                    is_static: method.modifiers.iter().any(|modifier| modifier == "static"),
                })
                .collect();
            self.classes.insert(
                class.fqn.clone(),
                TypeEntry {
                    name: class.name.clone(),
                    package: class.package.clone(),
                    supertypes,
                    methods,
                },
            );
        }
    }

    /// Returns the entry for a class FQN.
    #[must_use]
    pub fn entry(&self, fqn: &str) -> Option<&TypeEntry> {
        self.classes.get(fqn)
    }

    /// Resolves a written type name against the given imports and package.
    #[must_use]
    pub fn resolve(
        &self,
        written: &str,
        imports: &[crate::facts::ImportFact],
        package: Option<&str>,
    ) -> Option<String> {
        let name = strip_generics(written);
        if name.contains('.') {
            return Some(name);
        }
        for import in imports {
            if import.is_static {
                continue;
            }
            if import.alias.as_deref() == Some(name.as_str()) {
                return Some(import.path.clone());
            }
            if import
                .path
                .rsplit('.')
                .next()
                .is_some_and(|last| last == name)
            {
                return Some(import.path.clone());
            }
            if let Some(prefix) = import.path.strip_suffix(".*") {
                let candidate = format!("{prefix}.{name}");
                if self.classes.contains_key(&candidate) {
                    return Some(candidate);
                }
            }
        }
        if let Some(package) = package {
            let candidate = format!("{package}.{name}");
            if self.classes.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        self.unique_simple_name(&name)
    }

    /// Finds a class entry by package and simple name.
    #[must_use]
    pub fn find(&self, package: Option<&str>, name: &str) -> Option<&TypeEntry> {
        match package {
            Some(package) => self.classes.get(&format!("{package}.{name}")),
            None => self
                .unique_simple_name(name)
                .and_then(|fqn| self.classes.get(&fqn)),
        }
    }

    fn unique_simple_name(&self, name: &str) -> Option<String> {
        let mut found = None;
        for fqn in self.classes.keys() {
            if fqn.rsplit('.').next() == Some(name) {
                if found.is_some() {
                    return None;
                }
                found = Some(fqn.clone());
            }
        }
        found
    }

    /// Returns the class or ancestor FQN that declares a matching method.
    #[must_use]
    pub fn defines(&self, fqn: &str, name: &str, parameter_types: &[String]) -> Option<String> {
        let entry = self.classes.get(fqn)?;
        if entry
            .methods
            .iter()
            .any(|method| method.matches(name, parameter_types))
        {
            return Some(fqn.to_string());
        }
        self.defines_in_ancestors(fqn, name, parameter_types)
    }

    /// Returns the ancestor FQN that declares a matching method, if any.
    #[must_use]
    pub fn defines_in_ancestors(
        &self,
        fqn: &str,
        name: &str,
        parameter_types: &[String],
    ) -> Option<String> {
        let mut visited = BTreeSet::new();
        self.search_ancestors(fqn, name, parameter_types, &mut visited)
    }

    fn search_ancestors(
        &self,
        fqn: &str,
        name: &str,
        parameter_types: &[String],
        visited: &mut BTreeSet<String>,
    ) -> Option<String> {
        let entry = self.classes.get(fqn)?;
        for supertype in &entry.supertypes {
            if !visited.insert(supertype.clone()) {
                continue;
            }
            let Some(parent) = self.classes.get(supertype) else {
                continue;
            };
            if parent
                .methods
                .iter()
                .any(|method| method.matches(name, parameter_types))
            {
                return Some(supertype.clone());
            }
            if let Some(found) = self.search_ancestors(supertype, name, parameter_types, visited) {
                return Some(found);
            }
        }
        None
    }

    /// Number of indexed classes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.classes.len()
    }

    /// Whether nothing was indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }
}

/// One indexed class.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TypeEntry {
    /// Simple name.
    pub name: String,
    /// Package, when the class declares one.
    pub package: Option<String>,
    /// Resolved project supertypes (FQNs).
    pub supertypes: Vec<String>,
    /// Declared methods.
    pub methods: Vec<TypeMethod>,
}

/// One method signature, without the return type: an override is looked up by
/// name and parameter types.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct TypeMethod {
    /// Method name.
    pub name: String,
    /// Written parameter types; `<untyped>` for `def`.
    pub parameter_types: Vec<String>,
    /// Whether the method is private.
    pub is_private: bool,
    /// Whether the method is static.
    pub is_static: bool,
}

impl TypeMethod {
    /// Whether this signature matches `name` and `parameter_types`.
    #[must_use]
    pub fn matches(&self, name: &str, parameter_types: &[String]) -> bool {
        self.name == name
            && !self.is_private
            && self.parameter_types.len() == parameter_types.len()
            && self
                .parameter_types
                .iter()
                .zip(parameter_types)
                .all(|(left, right)| type_matches(left, right))
    }
}

/// Compares written parameter types; `def`/untyped matches anything, and simple
/// names are compared after dropping packages and generics.
#[must_use]
pub fn type_matches(left: &str, right: &str) -> bool {
    if left == "<untyped>" || right == "<untyped>" {
        return true;
    }
    simple_type(left) == simple_type(right)
}

fn simple_type(written: &str) -> String {
    let mut text = strip_generics(written);
    if let Some(index) = text.rfind('.') {
        text = text[index + 1..].to_string();
    }
    text.trim().to_string()
}

/// Strips generic arguments: `Page<Order>` becomes `Page`.
#[must_use]
pub fn strip_generics(written: &str) -> String {
    match written.find('<') {
        Some(index) => written[..index].trim().to_string(),
        None => written.trim().to_string(),
    }
}

/// Resolves a written supertype name to an FQN using the file's imports, its
/// package and the project's path index.
#[must_use]
pub fn resolve_type(
    written: &str,
    file: &FileSymbols,
    paths: &crate::paths::PathIndex,
) -> Option<String> {
    let name = strip_generics(written);
    if name.contains('.') {
        return Some(name);
    }
    for import in &file.imports {
        if import.is_static {
            continue;
        }
        if import.alias.as_deref() == Some(name.as_str()) {
            return Some(import.path.clone());
        }
        if import
            .path
            .rsplit('.')
            .next()
            .is_some_and(|last| last == name)
        {
            return Some(import.path.clone());
        }
        if let Some(prefix) = import.path.strip_suffix(".*") {
            let candidate = format!("{prefix}.{name}");
            if paths.file_of(&candidate).is_some() {
                return Some(candidate);
            }
        }
    }
    if let Some(package) = &file.package {
        let candidate = format!("{package}.{name}");
        if paths.file_of(&candidate).is_some() {
            return Some(candidate);
        }
    }
    paths.unique_simple_name(&name).map(str::to_string)
}

/// Which project indexes a run must build.
///
/// Mirrors [`FactPlan`](crate::facts::FactPlan): a rule declares what project
/// knowledge it needs, the engine unions the declarations, and the caller builds
/// only those indexes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectIndexNeeds(u8);

impl ProjectIndexNeeds {
    /// No project knowledge is needed.
    pub const EMPTY: Self = Self(0);
    /// The enum-constant index is needed.
    pub const ENUMS: Self = Self(1 << 0);
    /// The `@I18nText` producer/sink index is needed.
    pub const I18N: Self = Self(1 << 1);
    /// The type/method index used to resolve inheritance is needed.
    pub const TYPES: Self = Self(1 << 2);

    /// Returns the union of two needs.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns whether every need in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether nothing is needed.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Cheap pre-filter used to skip parsing files that cannot contribute.
    ///
    /// An enum declaration always spells the `enum` keyword and an `@I18nText`
    /// annotation always spells its name, so a file whose text contains neither
    /// cannot add an entry. The filter is deliberately conservative: matching text
    /// only costs one extra parse, missing text would silently shrink the index.
    /// The `enum` check requires the keyword form (`enum Name`), because package
    /// names such as `com.acme.enums` and words such as `enumeration` would
    /// otherwise send almost every file through a second parse.
    #[must_use]
    pub fn may_contain(self, text: &str) -> bool {
        (self.contains(Self::ENUMS) && declares_enum(text))
            || (self.contains(Self::I18N) && text.contains(I18N_TEXT_ANNOTATION))
    }
}

/// One enum constant declared by the project.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EnumConstant {
    /// Constant name as written: `Y` in `YesOrNoEnum.Y`.
    pub name: String,
    /// Simple name of the declaring enum.
    pub enum_name: String,
    /// Fully qualified name of the declaring enum.
    pub fqn: String,
    /// Gradle module (or directory-derived module) that declares the enum.
    pub module: String,
    /// Package of the declaring enum; `None` for the default package.
    pub package: Option<String>,
}

impl EnumConstant {
    /// Renders the constant for a diagnostic: `YesOrNoEnum.Y`.
    #[must_use]
    pub fn display(&self) -> String {
        format!("{}.{}", self.enum_name, self.name)
    }
}

/// Enum constant name to the enums declaring it.
///
/// Many enums declare the same code (`FAILED`, `N`, `Y`), so a constant name maps
/// to every declaration and the matching rule decides which one is in scope.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct EnumIndex {
    constants: BTreeMap<String, Vec<EnumConstant>>,
}

impl EnumIndex {
    /// Builds the index from declaration symbols of the files in scope.
    #[must_use]
    pub fn from_symbols(files: &[FileSymbols]) -> Self {
        let mut index = Self::default();
        for file in files {
            for class in &file.classes {
                index.add_class(class);
            }
        }
        index
    }

    /// Returns every enum declaring a constant named `name`.
    #[must_use]
    pub fn constants(&self, name: &str) -> &[EnumConstant] {
        self.constants.get(name).map_or(&[], Vec::as_slice)
    }

    /// Returns the number of distinct constant names.
    #[must_use]
    pub fn len(&self) -> usize {
        self.constants.len()
    }

    /// Returns the number of declared constants, counting repeated names.
    #[must_use]
    pub fn constant_count(&self) -> usize {
        self.constants.values().map(Vec::len).sum()
    }

    /// Returns whether the index holds no constant.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.constants.is_empty()
    }

    fn add_class(&mut self, class: &ClassFact) {
        if class.kind != ClassKind::Enum {
            return;
        }
        for field in &class.fields {
            if !is_enum_constant(class, field) {
                continue;
            }
            self.constants
                .entry(field.name.clone())
                .or_default()
                .push(EnumConstant {
                    name: field.name.clone(),
                    enum_name: class.name.clone(),
                    fqn: class.fqn.clone(),
                    module: class.module.clone(),
                    package: class.package.clone(),
                });
        }
    }
}

/// Whether the text contains the `enum` keyword, not merely the word fragment.
fn declares_enum(text: &str) -> bool {
    text.match_indices("enum").any(|(index, _)| {
        let before = text[..index].chars().next_back();
        let after = text[index + "enum".len()..].chars().next();
        let is_word_start = !before.is_some_and(|character| {
            character.is_alphanumeric() || character == '_' || character == '.'
        });
        let is_keyword_end = after.is_some_and(char::is_whitespace);
        is_word_start && is_keyword_end
    })
}

/// The parser models enum constants as `public static final` fields of the enum
/// type (`crates/groovylint-syntax/src/parser.rs`), so a constant is a field whose
/// type is its own enum and that has no initializer.
fn is_enum_constant(class: &ClassFact, field: &FieldFact) -> bool {
    field.type_name.as_deref() == Some(class.name.as_str())
        && field.initializer.is_none()
        && field.initializer_type.is_none()
}

/// A method whose parameter list contains [`I18N_TEXT_ANNOTATION`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct I18nSink {
    /// Fully qualified owner.
    pub owner: String,
    /// Simple owner name; a static call's receiver usually spells this.
    pub owner_name: String,
    /// Method or constructor name.
    pub name: String,
    /// Written parameter count.
    pub arity: usize,
    /// Indexes of the parameters annotated `@I18nText`.
    pub message_params: Vec<usize>,
}

/// `@I18nText` producers and sinks declared by the project.
///
/// Producers are keyed by method name only and sinks by name and arity. Type
/// resolution is not available during parsing, so a call site can only match on
/// what it spells; over-matching a producer suppresses a finding rather than
/// inventing one, which is the safe direction here.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct I18nIndex {
    /// Methods with `@I18nText` parameters, keyed by [`sink_key`].
    sinks: BTreeMap<String, Vec<I18nSink>>,
    producers: BTreeSet<String>,
}

impl I18nIndex {
    /// Builds the index from declaration symbols of the files in scope.
    #[must_use]
    pub fn from_symbols(files: &[FileSymbols]) -> Self {
        let mut index = Self::default();
        for file in files {
            for class in &file.classes {
                for method in &class.methods {
                    index.add_method(class, method);
                }
            }
        }
        index
    }

    /// Returns the sinks with this written name and arity.
    #[must_use]
    pub fn sinks(&self, name: &str, arity: usize) -> &[I18nSink] {
        self.sinks
            .get(&sink_key(name, arity))
            .map_or(&[], Vec::as_slice)
    }

    /// Returns whether a method with this name is annotated as an `@I18nText` producer.
    #[must_use]
    pub fn is_producer(&self, name: &str) -> bool {
        self.producers.contains(name)
    }

    /// Returns the number of declared sinks (methods, not parameters).
    #[must_use]
    pub fn sink_count(&self) -> usize {
        self.sinks.values().map(Vec::len).sum()
    }

    /// Returns the number of producer method names.
    #[must_use]
    pub fn producer_count(&self) -> usize {
        self.producers.len()
    }

    /// Returns whether neither a producer nor a sink is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sinks.is_empty() && self.producers.is_empty()
    }

    fn add_method(&mut self, class: &ClassFact, method: &MethodFact) {
        if has_annotation(&method.annotations, I18N_TEXT_ANNOTATION) {
            self.producers.insert(method.name.clone());
            return;
        }
        let message_params: Vec<usize> = method
            .parameters
            .iter()
            .enumerate()
            .filter(|(_, parameter)| has_annotation(&parameter.annotations, I18N_TEXT_ANNOTATION))
            .map(|(index, _)| index)
            .collect();
        if message_params.is_empty() {
            return;
        }
        self.sinks
            .entry(sink_key(&method.name, method.parameters.len()))
            .or_default()
            .push(I18nSink {
                owner: method.owner.clone(),
                owner_name: class.name.clone(),
                name: method.name.clone(),
                arity: method.parameters.len(),
                message_params,
            });
    }
}

/// Key for the sink map; a tuple key is not a valid JSON object key.
fn sink_key(name: &str, arity: usize) -> String {
    format!("{name}\u{1f}{arity}")
}

/// Matches an annotation by simple name, so the annotation may live in any package.
fn has_annotation(annotations: &[AnnotationFact], name: &str) -> bool {
    annotations
        .iter()
        .any(|annotation| annotation.name == name || annotation.name.ends_with(&format!(".{name}")))
}

/// Everything per-file rules can ask about the rest of the project.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ProjectIndex {
    /// Enum constants declared in the scanned files.
    pub enums: EnumIndex,
    /// `@I18nText` producers and sinks declared in the scanned files.
    pub i18n: I18nIndex,
    /// Which enum declarations a file may use. Configuration, not index data, so
    /// it is applied by the caller and never stored in an index file.
    #[serde(skip)]
    pub enum_visibility: EnumVisibility,
    /// Class declarations and inheritance, for rules that need to see ancestors.
    #[serde(default)]
    pub types: TypeIndex,

    /// Module of every file the index was built from, keyed by source path.
    ///
    /// Keys are strings so the index is a valid JSON document; paths are UTF-8
    /// in the source trees this index is built from.
    modules: BTreeMap<String, String>,
}

impl ProjectIndex {
    /// Builds the requested indexes from declaration symbols of the files in scope.
    #[must_use]
    pub fn from_symbols(files: &[FileSymbols], needs: ProjectIndexNeeds) -> Self {
        let mut modules = BTreeMap::new();
        for file in files {
            modules.insert(file.path.clone(), file.module.clone());
        }
        Self::from_parts(files, modules, needs)
    }

    /// Builds the indexes from declaration symbols plus the module of every
    /// scanned file.
    ///
    /// `modules` must cover the files the rules will be run on, not only the ones
    /// that declared something: a rule asks for its own module, and files that
    /// contribute no declaration are still linted.
    #[must_use]
    pub fn from_parts(
        files: &[FileSymbols],
        modules: BTreeMap<PathBuf, String>,
        needs: ProjectIndexNeeds,
    ) -> Self {
        let modules = modules
            .into_iter()
            .map(|(path, module)| (path.to_string_lossy().into_owned(), module))
            .collect();
        Self {
            enums: if needs.contains(ProjectIndexNeeds::ENUMS) {
                EnumIndex::from_symbols(files)
            } else {
                EnumIndex::default()
            },
            i18n: if needs.contains(ProjectIndexNeeds::I18N) {
                I18nIndex::from_symbols(files)
            } else {
                I18nIndex::default()
            },
            enum_visibility: EnumVisibility::default(),
            types: TypeIndex::default(),
            modules,
        }
    }

    /// Attaches the configured enum visibility policy.
    #[must_use]
    pub fn with_enum_visibility(mut self, visibility: EnumVisibility) -> Self {
        self.enum_visibility = visibility;
        self
    }

    /// Returns the module a file belongs to, when the index covers that file.
    ///
    /// A rule needs its own module to decide whether a declaration is in scope;
    /// rules that were given facts read it there instead.
    #[must_use]
    pub fn module_of(&self, path: &Path) -> Option<&str> {
        self.modules
            .get(path.to_string_lossy().as_ref())
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{EnumIndex, I18nIndex, ProjectIndex, ProjectIndexNeeds};
    use crate::facts::collect;
    use groovylint_syntax::parser::parse;

    fn symbols(source: &str) -> Vec<crate::facts::FileSymbols> {
        let parsed = parse(source).expect("source should parse");
        let facts = collect(
            std::path::Path::new("Example.groovy"),
            "app",
            &parsed.script,
        );
        vec![facts.symbols()]
    }

    #[test]
    fn indexes_enum_constants_with_their_module_and_package() {
        let files = symbols(
            "package com.acme.model\n\nenum YesOrNoEnum {\n    Y(\"Y\"),\n    N(\"N\")\n}\n",
        );
        let index = EnumIndex::from_symbols(&files);
        let owners = index.constants("Y");
        assert_eq!(owners.len(), 1);
        assert_eq!(owners[0].display(), "YesOrNoEnum.Y");
        assert_eq!(owners[0].module, "app");
        assert_eq!(owners[0].package.as_deref(), Some("com.acme.model"));
    }

    #[test]
    fn enum_constants_are_not_regular_static_fields() {
        let files = symbols(
            "package com.acme.model\n\nenum Mode {\n    ON,\n    OFF;\n\n    static final int COUNT = 2\n}\n",
        );
        let index = EnumIndex::from_symbols(&files);
        assert_eq!(index.constants("ON").len(), 1);
        assert_eq!(index.constants("COUNT"), []);
    }

    #[test]
    fn indexes_i18n_producers_by_name_and_sinks_by_name_and_arity() {
        let files = symbols(
            "package com.acme\n\nclass Panic {\n    @I18nText\n    static String getMessage(String key) { key }\n\n    static void noAuth(@I18nText String msg) { }\n}\n",
        );
        let index = I18nIndex::from_symbols(&files);
        assert!(index.is_producer("getMessage"));
        let sinks = index.sinks("noAuth", 1);
        assert_eq!(sinks.len(), 1);
        assert_eq!(sinks[0].owner_name, "Panic");
        assert_eq!(sinks[0].message_params, vec![0]);
    }

    #[test]
    fn project_index_skips_indexes_that_were_not_requested() {
        let files = symbols("package com.acme\n\nenum YesOrNoEnum { Y, N }\n");
        let index = ProjectIndex::from_symbols(&files, ProjectIndexNeeds::I18N);
        assert!(index.enums.is_empty());
        assert_eq!(
            index.module_of(std::path::Path::new("Example.groovy")),
            Some("app")
        );
    }

    #[test]
    fn parts_cover_files_that_contribute_no_declaration() {
        let files = symbols("package com.acme\n\nenum YesOrNoEnum { Y }\n");
        let mut modules = BTreeMap::new();
        modules.insert(
            std::path::PathBuf::from("Example.groovy"),
            "claim:claim-domain".to_string(),
        );
        modules.insert(
            std::path::PathBuf::from("Consumer.groovy"),
            "claim:claim-app".to_string(),
        );
        let index = ProjectIndex::from_parts(&files, modules, ProjectIndexNeeds::ENUMS);
        assert_eq!(
            index.module_of(std::path::Path::new("Consumer.groovy")),
            Some("claim:claim-app")
        );
    }

    #[test]
    fn text_filter_is_conservative_for_both_indexes() {
        assert!(ProjectIndexNeeds::ENUMS.may_contain("enum Mode { ON }"));
        assert!(ProjectIndexNeeds::ENUMS.may_contain("private enum Mode { ON }"));
        assert!(!ProjectIndexNeeds::ENUMS.may_contain("@I18nText String x"));
        assert!(!ProjectIndexNeeds::ENUMS.may_contain("package com.acme.enums"));
        assert!(!ProjectIndexNeeds::ENUMS.may_contain("enumeration of values"));
        assert!(!ProjectIndexNeeds::ENUMS.may_contain("Foo.enumValue"));
        assert!(ProjectIndexNeeds::I18N.may_contain("@I18nText String x"));
        assert!(!ProjectIndexNeeds::I18N.may_contain("enum Mode { ON }"));
        let both = ProjectIndexNeeds::ENUMS.union(ProjectIndexNeeds::I18N);
        assert!(both.may_contain("@I18nText String x"));
    }
}
