//! `CodeNarc` enhanced rules.

use std::collections::{BTreeMap, BTreeSet};

use groovylint_core::Severity;
use groovylint_semantics::{FactPlan, FileFacts};
use groovylint_syntax::ast::{ClassDecl, ExprKind, Item, MethodDecl};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{Category, DiagnosticSink, FileContext, FileRule, NodeRef, Rule, RuleMeta};

fn has_annotation(annotations: &[String], name: &str) -> bool {
    annotations
        .iter()
        .any(|annotation| annotation == name || annotation.ends_with(&format!(".{name}")))
}

/// Flags `Object` method overrides that lack `@Override`.
pub struct MissingOverrideAnnotationRule;

impl Rule for MissingOverrideAnnotationRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(FactPlan::CLASSES.union(FactPlan::METHODS))
    }
}

struct OverrideVisitor<'a, 'b> {
    index: &'a TypeIndex,
    sink: &'a mut DiagnosticSink<'b>,
}

impl crate::traverse::AstVisitor for OverrideVisitor<'_, '_> {
    fn enter(&mut self, node: NodeRef<'_>) {
        match node {
            NodeRef::Class(class) => {
                for method in methods(class) {
                    let parents: Vec<String> = class
                        .extends
                        .iter()
                        .cloned()
                        .chain(class.implements.iter().cloned())
                        .collect();
                    check_method(method, &parents, self.index, self.sink);
                }
            }
            NodeRef::Expr(expr) => {
                if let ExprKind::New {
                    type_name,
                    body: Some(items),
                    ..
                } = &expr.kind
                {
                    for method in items.iter().filter_map(|item| match item {
                        Item::Method(method) => Some(method),
                        _ => None,
                    }) {
                        check_method(
                            method,
                            std::slice::from_ref(type_name),
                            self.index,
                            self.sink,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    fn exit(&mut self, _node: NodeRef<'_>) {}
}

struct IndexBuilder<'a> {
    index: &'a mut TypeIndex,
}

impl crate::traverse::AstVisitor for IndexBuilder<'_> {
    fn enter(&mut self, node: NodeRef<'_>) {
        if let NodeRef::Class(class) = node {
            let mut info = TypeInfo::default();
            info.supertypes.extend(class.extends.iter().cloned());
            info.supertypes.extend(class.implements.iter().cloned());
            info.methods.extend(
                methods(class)
                    .filter(|method| !method.is_private)
                    .map(Signature::of),
            );
            self.index.types.insert(class.name.clone(), info);
        }
    }
    fn exit(&mut self, _node: NodeRef<'_>) {}
}

impl FileRule for MissingOverrideAnnotationRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let index = context
            .facts
            .map_or_else(|| TypeIndex::build(context.script), TypeIndex::from_facts);
        crate::traverse::walk_script(
            context.script,
            &mut OverrideVisitor {
                index: &index,
                sink,
            },
        );
    }
}

fn methods(class: &ClassDecl) -> impl Iterator<Item = &MethodDecl> {
    class.members.iter().filter_map(|member| match member {
        Item::Method(method) => Some(method),
        _ => None,
    })
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Signature {
    name: String,
    arity: usize,
    return_type: Option<String>,
}

impl Signature {
    fn of(method: &MethodDecl) -> Self {
        Self {
            name: method.name.clone(),
            arity: method.params.len(),
            return_type: method.return_type.clone(),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.name == other.name
            && self.arity == other.arity
            && (self.return_type.is_none() || self.return_type == other.return_type)
    }
}

#[derive(Default)]
struct TypeInfo {
    supertypes: Vec<String>,
    methods: BTreeSet<Signature>,
}

struct TypeIndex {
    types: BTreeMap<String, TypeInfo>,
}

impl TypeIndex {
    fn build(script: &groovylint_syntax::ast::Script) -> Self {
        let mut index = Self {
            types: BTreeMap::new(),
        };
        crate::traverse::walk_script(script, &mut IndexBuilder { index: &mut index });
        index
    }

    fn from_facts(facts: &FileFacts) -> Self {
        let mut types = BTreeMap::new();
        for class in &facts.classes {
            let mut info = TypeInfo::default();
            info.supertypes.extend(class.extends.iter().cloned());
            info.supertypes.extend(class.implements.iter().cloned());
            info.methods.extend(
                class
                    .methods
                    .iter()
                    .filter(|method| {
                        !method
                            .modifiers
                            .iter()
                            .any(|modifier| modifier == "private")
                    })
                    .map(|method| Signature {
                        name: method.name.clone(),
                        arity: method.parameter_types.len(),
                        return_type: method.return_type.clone(),
                    }),
            );
            types.insert(class.name.clone(), info);
        }
        Self { types }
    }

    fn defines(&self, name: &str, signature: &Signature, visited: &mut BTreeSet<String>) -> bool {
        let simple = name.rsplit('.').next().unwrap_or(name);
        if builtin_methods(simple)
            .iter()
            .any(|candidate| candidate.matches(signature))
        {
            return true;
        }
        if !visited.insert(simple.to_string()) {
            return false;
        }
        let Some(info) = self.types.get(simple) else {
            return false;
        };
        if info
            .methods
            .iter()
            .any(|candidate| candidate.matches(signature))
        {
            return true;
        }
        info.supertypes
            .iter()
            .any(|parent| self.defines(parent, signature, visited))
    }
}

fn builtin_methods(name: &str) -> BTreeSet<Signature> {
    let entries: &[(&str, &[&str])] = &[
        ("Runnable", &["run"]),
        ("Callable", &["call"]),
        ("Comparator", &["compare"]),
        ("Iterable", &["iterator"]),
        ("AutoCloseable", &["close"]),
    ];
    entries
        .iter()
        .filter(|(candidate, _)| *candidate == name)
        .flat_map(|(_, methods)| methods.iter())
        .map(|method| Signature {
            name: (*method).to_string(),
            arity: if *method == "compare" { 2 } else { 0 },
            return_type: None,
        })
        .collect()
}

/// Reports `equals`, `hashCode`, `toString`, `clone` and `finalize` overrides
/// that are missing `@Override`.
fn check_method(
    method: &MethodDecl,
    parents: &[String],
    index: &TypeIndex,
    sink: &mut DiagnosticSink<'_>,
) {
    if has_annotation(&method.annotations, "Override") {
        return;
    }
    if method.is_static || method.is_private {
        return;
    }
    let object_override = match method.name.as_str() {
        "equals" => method.params.len() == 1 && takes_object(&method.params[0]),
        "hashCode" | "toString" | "clone" | "finalize" => method.params.is_empty(),
        _ => false,
    };
    let signature = Signature::of(method);
    let inherited = parents.iter().any(|parent| {
        let mut visited = BTreeSet::new();
        index.defines(parent, &signature, &mut visited)
    });
    if !object_override && !inherited {
        return;
    }
    sink.report(
        method.span,
        format!(
            "Method '{}' is overriding a method in '{}' but is not annotated with @Override.",
            method.name,
            parents.first().map_or("java.lang.Object", String::as_str)
        ),
    );
}

fn takes_object(param: &groovylint_syntax::ast::Param) -> bool {
    match &param.type_name {
        None => true,
        Some(type_name) => matches!(type_name.as_str(), "Object" | "java.lang.Object"),
    }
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
