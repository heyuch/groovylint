//! `CodeNarc` enhanced rules.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use groovylint_core::{Severity, Span};
use groovylint_semantics::facts::AnnotationFact;
use groovylint_semantics::{
    ClassFact, FactPlan, FileFacts, ImportFact, MethodFact, ProjectIndexNeeds, TypeIndex,
};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::NodeRef;
use crate::rule::{Category, DiagnosticSink, FileContext, FileRule, Rule, RuleMeta};
use crate::traverse::{AstVisitor, walk_script};
use groovylint_syntax::ast::{ClassDecl, ExprKind, Item, MethodDecl};

fn has_annotation(annotations: &[AnnotationFact], name: &str) -> bool {
    annotations.iter().any(|annotation| {
        annotation.name == name
            || annotation
                .qualified
                .as_deref()
                .is_some_and(|qualified| qualified.ends_with(&format!(".{name}")))
    })
}

/// Flags inherited-method overrides that lack `@Override`.
///
/// The project index supplies the ancestors declared in other files; the file's
/// own declarations are used as a fallback, so same-file inheritance is checked
/// even when no project index was built.
pub struct MissingOverrideAnnotationRule;

impl Rule for MissingOverrideAnnotationRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(
            FactPlan::CLASSES
                .union(FactPlan::METHODS)
                .union(FactPlan::ANNOTATIONS),
        )
    }

    fn project_index(&self) -> ProjectIndexNeeds {
        ProjectIndexNeeds::TYPES
    }
}

impl FileRule for MissingOverrideAnnotationRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let Some(facts) = context.facts else {
            return;
        };
        let project = &context.project.types;
        let local = LocalTypes::build(facts);
        let imports = &facts.imports;
        let package = facts.package.as_deref();
        let mut scan = Scan::default();
        walk_script(context.script, &mut scan);

        for class in &facts.classes {
            for method in &class.methods {
                let parameters = scan
                    .parameters
                    .get(&method.span)
                    .cloned()
                    .unwrap_or_else(|| {
                        method
                            .parameter_types
                            .iter()
                            .map(|written| (written.clone(), false))
                            .collect()
                    });
                let Some(ancestors) = overridden_in(
                    class,
                    method,
                    &parameters,
                    project,
                    &local,
                    imports,
                    package,
                ) else {
                    continue;
                };
                sink.report(method.span, message(&method.name, &ancestors));
            }
        }

        for method in &scan.anonymous {
            let Some(ancestors) = anonymous_override(method, project, &local, imports, package)
            else {
                continue;
            };
            sink.report(method.span, message(&method.name, &ancestors));
        }
    }
}

/// AST-only facts the rule needs: methods with default arguments (`CodeNarc` does
/// not treat them as overrides) and anonymous-class bodies (absent from
/// [`FileFacts`]).
#[derive(Default)]
struct Scan {
    /// Method span -> written parameter types with their "has default" flag.
    parameters: HashMap<Span, Vec<(String, bool)>>,
    anonymous: Vec<AnonymousMethod>,
}

/// One method declared in an anonymous class body.
struct AnonymousMethod {
    type_name: String,
    name: String,
    span: Span,
    parameters: Vec<(String, bool)>,
    has_override: bool,
}

impl AstVisitor for Scan {
    fn enter(&mut self, node: NodeRef<'_>) {
        match node {
            NodeRef::Class(class) => {
                for method in methods(class) {
                    let parameters = method
                        .params
                        .iter()
                        .map(|parameter| {
                            (
                                parameter
                                    .type_name
                                    .clone()
                                    .unwrap_or_else(|| "<untyped>".to_string()),
                                parameter.default_value.is_some(),
                            )
                        })
                        .collect();
                    self.parameters.insert(method.span, parameters);
                }
            }
            NodeRef::Expr(expr) => {
                let ExprKind::New {
                    type_name,
                    body: Some(items),
                    ..
                } = &expr.kind
                else {
                    return;
                };
                for method in items.iter().filter_map(|item| match item {
                    Item::Method(method) => Some(method),
                    _ => None,
                }) {
                    self.anonymous.push(AnonymousMethod {
                        type_name: type_name.clone(),
                        name: method.name.clone(),
                        span: method.span,
                        parameters: method
                            .params
                            .iter()
                            .map(|parameter| {
                                (
                                    parameter
                                        .type_name
                                        .clone()
                                        .unwrap_or_else(|| "<untyped>".to_string()),
                                    parameter.default_value.is_some(),
                                )
                            })
                            .collect(),
                        has_override: method
                            .annotations
                            .iter()
                            .any(|annotation| annotation == "Override"),
                    });
                }
            }
            _ => {}
        }
    }

    fn exit(&mut self, _node: NodeRef<'_>) {}
}

fn methods(class: &ClassDecl) -> impl Iterator<Item = &MethodDecl> {
    class.members.iter().filter_map(|member| match member {
        Item::Method(method) => Some(method),
        _ => None,
    })
}

fn anonymous_override(
    method: &AnonymousMethod,
    project: &TypeIndex,
    local: &LocalTypes,
    imports: &[ImportFact],
    package: Option<&str>,
) -> Option<BTreeSet<String>> {
    if method.has_override {
        return None;
    }
    let variants = variants(&method.parameters);
    let mut ancestors = BTreeSet::new();
    for variant in &variants {
        let ancestor = project
            .resolve(&method.type_name, imports, package)
            .and_then(|fqn| project.defines(&fqn, &method.name, variant))
            .or_else(|| local.defines(&method.type_name, &method.name, variant, imports, package))
            .or_else(|| builtin_for_type(&method.type_name, &method.name, variant))
            .or_else(|| object_ancestor(&method.name, variant))?;
        ancestors.insert(ancestor);
    }
    Some(ancestors)
}

fn builtin_for_type(type_name: &str, name: &str, parameters: &[String]) -> Option<String> {
    let entries: &[(&str, &[&str], usize)] = &[
        ("Runnable", &["run"], 0),
        ("Callable", &["call"], 0),
        ("Comparator", &["compare"], 2),
        ("Iterable", &["iterator"], 0),
        ("AutoCloseable", &["close"], 0),
    ];
    let simple = type_name.rsplit('.').next().unwrap_or(type_name);
    for (interface, methods, arity) in entries {
        if *interface == simple && methods.contains(&name) && parameters.len() == *arity {
            return Some((*interface).to_string());
        }
    }
    None
}

/// Returns every ancestor that declares one of the method's possible
/// signatures, or `None` when the method is not an override.
///
/// A method with default arguments stands for several signatures: `CodeNarc` only
/// reports when **every** variant (with the trailing defaulted parameters
/// removed) matches some supertype, and the message names all of them.
fn overridden_in(
    class: &ClassFact,
    method: &MethodFact,
    parameters: &[(String, bool)],
    project: &TypeIndex,
    local: &LocalTypes,
    imports: &[ImportFact],
    package: Option<&str>,
) -> Option<BTreeSet<String>> {
    if has_annotation(&method.annotations, "Override") {
        return None;
    }
    let variants = variants(parameters);
    let mut ancestors = BTreeSet::new();
    for variant in &variants {
        let ancestor = project
            .defines_in_ancestors(&class.fqn, &method.name, variant)
            .or_else(|| {
                local.defines_in_ancestors(&class.fqn, &method.name, variant, imports, package)
            })
            .or_else(|| builtin_ancestor(class, &method.name, variant))
            .or_else(|| object_ancestor(&method.name, variant))?;
        ancestors.insert(ancestor);
    }
    Some(ancestors)
}

/// `equals`, `hashCode`, `toString`, `clone` and `finalize` are declared by
/// `Object`, which is not part of the project index.
fn object_ancestor(name: &str, parameters: &[String]) -> Option<String> {
    let matches = match name {
        "equals" => {
            parameters.len() == 1
                && parameters[0]
                    .rsplit('.')
                    .next()
                    .is_some_and(|type_name| type_name == "Object" || type_name == "<untyped>")
        }
        "hashCode" | "toString" | "clone" | "finalize" => parameters.is_empty(),
        _ => false,
    };
    matches.then(|| "java.lang.Object".to_string())
}

/// Interfaces from the JDK whose methods are known without a type index.
fn builtin_ancestor(class: &ClassFact, name: &str, parameters: &[String]) -> Option<String> {
    let entries: &[(&str, &[&str], usize)] = &[
        ("Runnable", &["run"], 0),
        ("Callable", &["call"], 0),
        ("Comparator", &["compare"], 2),
        ("Iterable", &["iterator"], 0),
        ("AutoCloseable", &["close"], 0),
    ];
    let written: Vec<&str> = class
        .extends
        .iter()
        .chain(&class.implements)
        .map(String::as_str)
        .collect();
    for (interface, methods, arity) in entries {
        if !written
            .iter()
            .any(|parent| parent.rsplit('.').next() == Some(*interface))
        {
            continue;
        }
        if methods.contains(&name) && parameters.len() == *arity {
            return Some((*interface).to_string());
        }
    }
    None
}

fn message(name: &str, ancestors: &BTreeSet<String>) -> String {
    let listed: Vec<String> = ancestors
        .iter()
        .map(|ancestor| format!("'{ancestor}'"))
        .collect();
    format!(
        "Method '{name}' is overriding a method in {} but is not annotated with @Override.",
        listed.join(", ")
    )
}

/// All signatures a method with default arguments stands for.
fn variants(parameters: &[(String, bool)]) -> Vec<Vec<String>> {
    let defaults = parameters
        .iter()
        .filter(|(_, has_default)| *has_default)
        .count();
    (0..=defaults)
        .map(|to_remove| {
            let mut remaining = to_remove;
            let mut kept: Vec<String> = Vec::new();
            for (written, has_default) in parameters.iter().rev() {
                if *has_default && remaining > 0 {
                    remaining -= 1;
                    continue;
                }
                kept.push(written.clone());
            }
            kept.reverse();
            kept
        })
        .collect()
}

/// The file's own declarations, used when the project index has no entry (for
/// example a single-file unit test).
struct LocalTypes {
    classes: BTreeMap<String, LocalEntry>,
}

struct LocalEntry {
    supertypes: Vec<String>,
    methods: Vec<LocalMethod>,
}

struct LocalMethod {
    name: String,
    parameter_types: Vec<String>,
    is_private: bool,
}

impl LocalTypes {
    fn build(facts: &FileFacts) -> Self {
        let mut classes = BTreeMap::new();
        for class in &facts.classes {
            let supertypes = class
                .extends
                .iter()
                .chain(&class.implements)
                .cloned()
                .collect();
            let methods = class
                .methods
                .iter()
                .map(|method| LocalMethod {
                    name: method.name.clone(),
                    parameter_types: method.parameter_types.clone(),
                    is_private: method
                        .modifiers
                        .iter()
                        .any(|modifier| modifier == "private"),
                })
                .collect();
            classes.insert(
                class.fqn.clone(),
                LocalEntry {
                    supertypes,
                    methods,
                },
            );
        }
        Self { classes }
    }

    fn defines(
        &self,
        written: &str,
        name: &str,
        parameter_types: &[String],
        imports: &[ImportFact],
        package: Option<&str>,
    ) -> Option<String> {
        let fqn = self.resolve(written, imports, package)?;
        let entry = self.classes.get(&fqn)?;
        if entry
            .methods
            .iter()
            .any(|method| method_matches(method, name, parameter_types))
        {
            return Some(fqn);
        }
        self.defines_in_ancestors(&fqn, name, parameter_types, imports, package)
    }

    fn defines_in_ancestors(
        &self,
        fqn: &str,
        name: &str,
        parameter_types: &[String],
        imports: &[ImportFact],
        package: Option<&str>,
    ) -> Option<String> {
        let mut visited = BTreeSet::new();
        self.search(fqn, name, parameter_types, imports, package, &mut visited)
    }

    fn search(
        &self,
        fqn: &str,
        name: &str,
        parameter_types: &[String],
        imports: &[ImportFact],
        package: Option<&str>,
        visited: &mut BTreeSet<String>,
    ) -> Option<String> {
        let entry = self.classes.get(fqn)?;
        for written in &entry.supertypes {
            let Some(parent) = self.resolve(written, imports, package) else {
                continue;
            };
            if !visited.insert(parent.clone()) {
                continue;
            }
            let Some(entry) = self.classes.get(&parent) else {
                continue;
            };
            if entry
                .methods
                .iter()
                .any(|method| method_matches(method, name, parameter_types))
            {
                return Some(parent);
            }
            if let Some(found) =
                self.search(&parent, name, parameter_types, imports, package, visited)
            {
                return Some(found);
            }
        }
        None
    }

    fn resolve(
        &self,
        written: &str,
        imports: &[ImportFact],
        package: Option<&str>,
    ) -> Option<String> {
        let name = groovylint_semantics::strip_generics(written);
        if name.contains('.') {
            return self.classes.contains_key(&name).then_some(name);
        }
        for import in imports {
            if import.is_static {
                continue;
            }
            let alias_matches = import.alias.as_deref() == Some(name.as_str())
                || import.path.rsplit('.').next() == Some(name.as_str());
            let candidate = if alias_matches {
                import.path.clone()
            } else if let Some(prefix) = import.path.strip_suffix(".*") {
                format!("{prefix}.{name}")
            } else {
                continue;
            };
            if self.classes.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        if let Some(package) = package {
            let candidate = format!("{package}.{name}");
            if self.classes.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        let mut found = None;
        for fqn in self.classes.keys() {
            if fqn.rsplit('.').next() == Some(name.as_str()) {
                if found.is_some() {
                    return None;
                }
                found = Some(fqn.clone());
            }
        }
        found
    }
}

fn method_matches(method: &LocalMethod, name: &str, parameter_types: &[String]) -> bool {
    method.name == name
        && !method.is_private
        && method.parameter_types.len() == parameter_types.len()
        && method
            .parameter_types
            .iter()
            .zip(parameter_types)
            .all(|(left, right)| groovylint_semantics::type_matches(left, right))
}

/// Descriptors for enhanced rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![descriptor(
        RuleMeta::new(
            "MissingOverrideAnnotation",
            "org.codenarc.rule.enhanced.MissingOverrideAnnotationRule",
            Category::Enhanced,
            Severity::Info,
            "Checks for overrides without @Override.",
        ),
        || RuleInstanceImpl::File(Box::new(MissingOverrideAnnotationRule)),
    )]
}
