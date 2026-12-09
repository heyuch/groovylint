//! Architecture rule evaluation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use groovylint_core::{Severity, Span};
use regex::Regex;

use crate::facts::{AnnotationFact, ClassFact, FieldFact, MethodFact, ParameterFact, ReturnKind};
use crate::model::{
    ArchConfig, ClassKind, ClassPredicate, ConstantSpec, Constraint, Count, DelegationSpec,
    FieldPredicate, FieldTypeSpec, MemberKind, MemberPredicate, MethodPredicate, ModulePredicate,
    PackagePredicate, PatternList, Rule, Severity as ArchSeverity, Target, TargetRef, TargetType,
    TypeValue, Visibility,
};
use crate::project::{Edge, Project, ReturnNullness};

/// One architecture finding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchFinding {
    pub path: PathBuf,
    pub span: Span,
    pub rule: String,
    pub severity: Severity,
    pub message: String,
    pub help: Option<String>,
}

/// Evaluates the configured rules against a project.
#[must_use]
/// Whether a finding belongs to the source set its rule declares.
///
/// The project graph contains test declarations too (the changed-file scope of a
/// branch includes them), but a `main`-only rule must not fire on a test
/// application; `ArchUnit` expresses the same thing with `DO_NOT_INCLUDE_TESTS`.
fn in_source_set(on: crate::model::SourceSet, path: &std::path::Path) -> bool {
    let is_test = path.to_string_lossy().contains("/src/test/");
    match on {
        crate::model::SourceSet::Main => !is_test,
        crate::model::SourceSet::Test => is_test,
    }
}

/// Which input the evaluation may assume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunMode {
    /// Every source file contributed symbols and edges.
    Full,
    /// Only the changed files and the declarations they reference are present.
    Changed,
}

/// Findings plus what the mode made impossible to evaluate.
pub struct ArchReport {
    /// Findings in the evaluated rules.
    pub findings: Vec<ArchFinding>,
    /// Rules skipped because they need the full graph.
    pub skipped_global: usize,
    /// Whether structure groups were skipped because they need the full graph.
    pub skipped_structure: bool,
}

/// Evaluates every rule; the full-graph entry point.
pub fn check(config: &ArchConfig, project: &Project) -> Vec<ArchFinding> {
    check_in(config, project, RunMode::Full).findings
}

/// Evaluates the rules the mode can answer.
///
/// In [`RunMode::Changed`] the project graph is a subset: global rules
/// (`acyclic`, `children`, `counts`) and structure groups are skipped and
/// reported, because a missing edge from an unchanged file would make them claim
/// more than the input proves.
pub fn check_in(config: &ArchConfig, project: &Project, mode: RunMode) -> ArchReport {
    let mut evaluator = Evaluator {
        config,
        project,
        target_cache: BTreeMap::new(),
        target_stack: BTreeSet::new(),
        findings: Vec::new(),
        index: EdgeIndex::default(),
    };
    let mut skipped_global = 0;
    for rule in &config.rules {
        if mode == RunMode::Changed && !rule.scope.runs_on_changed_files() {
            skipped_global += 1;
            continue;
        }
        let start = evaluator.findings.len();
        evaluator.evaluate_rule(rule);
        let produced: Vec<ArchFinding> = evaluator.findings.split_off(start);
        evaluator.findings.extend(
            produced
                .into_iter()
                .filter(|finding| in_source_set(rule.on, &finding.path)),
        );
    }
    let mut skipped_structure = false;
    if mode == RunMode::Full {
        evaluator
            .findings
            .extend(crate::structure::check(config, project));
    } else if !config.structures.is_empty() {
        skipped_structure = true;
    }
    evaluator.findings.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.span.start.cmp(&right.span.start))
            .then_with(|| left.rule.cmp(&right.rule))
            .then_with(|| left.message.cmp(&right.message))
    });
    // The edge table is deduplicated where it is built, so a dependency yields one
    // finding per site. Deduplicating here would hide a duplicate that the graph
    // export would still see.
    ArchReport {
        findings: evaluator.findings,
        skipped_global,
        skipped_structure,
    }
}

struct Evaluator<'a> {
    config: &'a ArchConfig,
    project: &'a Project,
    // Shared rather than cloned: a containing target is resolved once per node
    // that asks about it, and a set of every class FQN is not cheap to copy.
    target_cache: BTreeMap<String, Rc<BTreeSet<String>>>,
    target_stack: BTreeSet<String>,
    findings: Vec<ArchFinding>,
    index: EdgeIndex,
}

/// Edges grouped by the node they leave from, one map per source granularity.
///
/// Dependency rules ask "what does this node depend on". Walking every edge of
/// the project to answer that for every rule made a 24k-file run take minutes;
/// the index turns it into one lookup per matched node.
#[derive(Default)]
#[allow(clippy::struct_field_names)]
struct EdgeIndex {
    by_class: Option<BTreeMap<String, Vec<usize>>>,
    by_package: Option<BTreeMap<String, Vec<usize>>>,
    by_module: Option<BTreeMap<String, Vec<usize>>>,
}

impl EdgeIndex {
    fn get(&self, target_type: TargetType) -> Option<&BTreeMap<String, Vec<usize>>> {
        match target_type {
            TargetType::Class => self.by_class.as_ref(),
            TargetType::Package => self.by_package.as_ref(),
            TargetType::Module => self.by_module.as_ref(),
            TargetType::Method => None,
        }
    }

    fn slot(
        &mut self,
        target_type: TargetType,
    ) -> Option<&mut Option<BTreeMap<String, Vec<usize>>>> {
        match target_type {
            TargetType::Class => Some(&mut self.by_class),
            TargetType::Package => Some(&mut self.by_package),
            TargetType::Module => Some(&mut self.by_module),
            TargetType::Method => None,
        }
    }
}

/// A dependency entry with its target set resolved once per rule.
///
/// Resolving inside the edge loop cloned a set of every matching FQN per edge.
struct Resolved {
    target_type: TargetType,
    nodes: Rc<BTreeSet<String>>,
}

impl Evaluator<'_> {
    fn evaluate_rule(&mut self, rule: &Rule) {
        let target_type = self.target_type(&rule.target);
        let Some(target_type) = target_type else {
            return;
        };
        let nodes = self.target_nodes(&rule.target);
        if nodes.is_empty() {
            for constraint in &rule.must.constraints {
                if matches!(constraint, Constraint::Exist(true)) {
                    self.push_root(rule, "target matches no node");
                }
            }
            return;
        }
        self.evaluate_constraints(rule, target_type, &nodes, &rule.must.constraints);
    }

    fn evaluate_constraints(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        constraints: &[Constraint],
    ) {
        for constraint in constraints {
            match constraint {
                Constraint::DependOnlyOn(dependencies) => {
                    self.evaluate_dependencies(rule, target_type, nodes, dependencies, false);
                }
                Constraint::NotDependOn(dependencies) => {
                    self.evaluate_dependencies(rule, target_type, nodes, dependencies, true);
                }
                Constraint::AnnotatedWith(annotations) => {
                    self.evaluate_annotations(rule, target_type, nodes, annotations, false);
                }
                Constraint::NotAnnotatedWith(annotations) => {
                    self.evaluate_annotations(rule, target_type, nodes, annotations, true);
                }
                Constraint::AnnotationArgument(argument) => {
                    self.evaluate_annotation_argument(rule, target_type, nodes, argument);
                }
                Constraint::Extend(supertype) => {
                    self.evaluate_extend(rule, target_type, nodes, supertype);
                }
                Constraint::Implement(supertypes) => {
                    self.evaluate_implement(rule, target_type, nodes, supertypes);
                }
                Constraint::Exist(exist) => self.evaluate_exist(rule, target_type, nodes, *exist),
                Constraint::AllMembers(predicates) => {
                    self.evaluate_all_members(rule, target_type, nodes, predicates);
                }
                Constraint::AllMethods(predicates) => {
                    self.evaluate_all_methods(rule, target_type, nodes, predicates);
                }
                Constraint::AllFields(predicates) => {
                    self.evaluate_all_fields(rule, target_type, nodes, predicates);
                }
                Constraint::RawReturnType(type_name) => {
                    self.evaluate_method_signature(rule, target_type, nodes, type_name, false);
                }
                Constraint::NotRawReturnType(type_names) => {
                    self.evaluate_method_signature_not(rule, target_type, nodes, type_names);
                }
                Constraint::AllParams(predicates) => {
                    self.evaluate_all_params(rule, target_type, nodes, predicates);
                }
                Constraint::Visibility(visibility) => {
                    self.evaluate_visibility(rule, target_type, nodes, *visibility);
                }
                Constraint::Children(children) => {
                    self.evaluate_children(rule, target_type, nodes, children);
                }
                Constraint::Counts(counts) => {
                    self.evaluate_counts(rule, target_type, nodes, counts);
                }
                Constraint::Acyclic(acyclic) => {
                    self.evaluate_acyclic(rule, target_type, nodes, *acyclic);
                }
                Constraint::AllMethodsWhere { match_, must } => {
                    self.evaluate_all_methods_where(rule, target_type, nodes, match_, must);
                }
                Constraint::ReturnsConstantOf(spec) => {
                    self.evaluate_returns_constant_of(rule, target_type, nodes, spec);
                }
                Constraint::FieldType(specs) => {
                    self.evaluate_field_types(rule, target_type, nodes, specs);
                }
                Constraint::NotDelegatesTo(spec) => {
                    self.evaluate_not_delegates_to(rule, target_type, nodes, spec);
                }
                Constraint::NotReturnsNull => {
                    self.evaluate_not_returns_null(rule, target_type, nodes);
                }
            }
        }
    }

    fn target_type(&self, reference: &TargetRef) -> Option<TargetType> {
        match reference {
            TargetRef::Named(name) => self.config.targets.get(name).map(Target::target_type),
            TargetRef::Inline(target) => Some(target.target_type()),
        }
    }

    fn target_nodes(&mut self, reference: &TargetRef) -> Rc<BTreeSet<String>> {
        match reference {
            TargetRef::Named(name) => {
                if let Some(cached) = self.target_cache.get(name) {
                    return Rc::clone(cached);
                }
                if !self.target_stack.insert(name.clone()) {
                    return Rc::new(BTreeSet::new());
                }
                let nodes = if let Some(target) = self.config.targets.get(name) {
                    self.evaluate_target(target)
                } else {
                    BTreeSet::new()
                };
                self.target_stack.remove(name);
                let shared = Rc::new(nodes);
                self.target_cache.insert(name.clone(), Rc::clone(&shared));
                shared
            }
            TargetRef::Inline(target) => Rc::new(self.evaluate_target(target)),
        }
    }

    fn evaluate_target(&mut self, target: &Target) -> BTreeSet<String> {
        let candidates = self.nodes_of_type(target.target_type());
        candidates
            .into_iter()
            .filter(|node| self.matches_target(target, node))
            .collect()
    }

    fn nodes_of_type(&self, target_type: TargetType) -> Vec<String> {
        match target_type {
            TargetType::Module => self.project.module_ids(),
            TargetType::Package => self.project.packages.iter().cloned().collect(),
            TargetType::Class => self
                .project
                .class_ids
                .values()
                .map(|class| self.project.class_node_for(class))
                .collect(),
            TargetType::Method => self
                .project
                .class_ids
                .values()
                .flat_map(|class| {
                    let node = self.project.class_node_for(class);
                    class.methods.iter().map(move |method| method.id_for(&node))
                })
                .collect(),
        }
    }

    fn matches_target(&mut self, target: &Target, node: &str) -> bool {
        match target {
            Target::Module(target) => {
                let Some(module) = self.project.modules.get(node) else {
                    return false;
                };
                target.predicates.iter().all(|predicate| match predicate {
                    ModulePredicate::Name(patterns) => matches_name(patterns, &module.name),
                    ModulePredicate::NameMatches(pattern) => matches_regex(pattern, &module.name),
                    ModulePredicate::Path(patterns) => matches_name(patterns, &module.id),
                    ModulePredicate::AnyOf(refs) => self.target_nodes_any(refs, node),
                    ModulePredicate::Not(inner) => {
                        !self.matches_target(&Target::Module((**inner).clone()), node)
                    }
                })
            }
            Target::Package(target) => target.predicates.iter().all(|predicate| match predicate {
                PackagePredicate::Name(patterns) => patterns
                    .patterns
                    .iter()
                    .any(|pattern| matches_package(pattern, node)),
                PackagePredicate::NameMatches(pattern) => matches_regex(pattern, node),
                PackagePredicate::In(reference) => self.node_in_target(node, reference),
                PackagePredicate::AnyOf(refs) => self.target_nodes_any(refs, node),
                PackagePredicate::Not(inner) => {
                    !self.matches_target(&Target::Package((**inner).clone()), node)
                }
            }),
            Target::Class(target) => {
                let Some(class) = self.project.class(node) else {
                    return false;
                };
                target
                    .predicates
                    .iter()
                    .all(|predicate| self.matches_class_predicate(class, node, predicate))
            }
            Target::Method(target) => {
                let Some(method) = self.method(node).cloned() else {
                    return false;
                };
                target
                    .predicates
                    .iter()
                    .all(|predicate| self.matches_method_predicate(&method, node, predicate))
            }
        }
    }

    fn matches_class_predicate(
        &mut self,
        class: &ClassFact,
        node: &str,
        predicate: &ClassPredicate,
    ) -> bool {
        match predicate {
            ClassPredicate::Name(patterns) => {
                // A configuration may name a class by its simple name or its FQN;
                // both are useful (`AppContext` vs `com.bytesforce.pub.AppContext`).
                matches_name(patterns, &class.name) || matches_name(patterns, &class.fqn)
            }
            ClassPredicate::NameMatches(pattern) => matches_regex(pattern, &class.name),
            ClassPredicate::In(reference) => self.node_in_target(node, reference),
            ClassPredicate::AnyOf(refs) => self.target_nodes_any(refs, node),
            ClassPredicate::Not(inner) => {
                !self.matches_target(&Target::Class((**inner).clone()), node)
            }
            ClassPredicate::Kind(kind) => class.kind == ast_kind(*kind),
            ClassPredicate::Abstract(abstract_) => class.is_abstract == *abstract_,
            ClassPredicate::Nested(nested) => class.is_nested == *nested,
            ClassPredicate::Extends(supertype) => class
                .extends
                .as_deref()
                .is_some_and(|name| type_matches(name, supertype)),
            ClassPredicate::Implements(supertypes) => supertypes.iter().all(|supertype| {
                class
                    .implements
                    .iter()
                    .any(|name| type_matches(name, supertype))
            }),
            ClassPredicate::AnnotatedWith(annotations) => {
                has_annotations(&class.annotations, annotations)
            }
        }
    }

    fn matches_method_predicate(
        &mut self,
        method: &MethodFact,
        node: &str,
        predicate: &MethodPredicate,
    ) -> bool {
        match predicate {
            MethodPredicate::Name(patterns) => matches_name(patterns, &method.name),
            MethodPredicate::NameMatches(pattern) => matches_regex(pattern, &method.name),
            MethodPredicate::In(reference) => self.node_in_target(&method.owner, reference),
            MethodPredicate::AnyOf(refs) => self.target_nodes_any(refs, node),
            MethodPredicate::Not(inner) => {
                !self.matches_target(&Target::Method((**inner).clone()), node)
            }
            MethodPredicate::AnnotatedWith(annotations) => {
                has_annotations(&method.annotations, annotations)
            }
            MethodPredicate::Modifiers(modifiers) => modifiers
                .iter()
                .all(|modifier| method.modifiers.contains(&modifier_name(*modifier))),
            MethodPredicate::ParamCount(count) => method.parameters.len() == *count,
            MethodPredicate::RawReturnType(type_name) => method
                .return_type
                .as_deref()
                .is_some_and(|return_type| type_matches(return_type, type_name)),
        }
    }

    fn node_in_target(&mut self, node: &str, reference: &TargetRef) -> bool {
        let Some(target_type) = self.target_type(reference) else {
            return false;
        };
        let owner = if let Some(class) = self.project.class(node) {
            match target_type {
                TargetType::Module => Some(class.module.clone()),
                TargetType::Package => Some(
                    class
                        .package
                        .clone()
                        .unwrap_or_else(|| "(default)".to_string()),
                ),
                TargetType::Class => Some(node.to_string()),
                TargetType::Method => None,
            }
        } else if self.project.packages.contains(node) {
            match target_type {
                TargetType::Module => self.project.package_module(node).map(ToString::to_string),
                TargetType::Package => Some(node.to_string()),
                TargetType::Class | TargetType::Method => None,
            }
        } else if let Some(method) = self.method(node) {
            match target_type {
                TargetType::Class => Some(method.owner.clone()),
                TargetType::Module => self
                    .project
                    .class(&method.owner)
                    .map(|class| class.module.clone()),
                TargetType::Package => self.project.class(&method.owner).map(|class| {
                    class
                        .package
                        .clone()
                        .unwrap_or_else(|| "(default)".to_string())
                }),
                TargetType::Method => None,
            }
        } else {
            None
        };
        owner.is_some_and(|owner| self.target_nodes(reference).contains(&owner))
    }

    fn target_nodes_any(&mut self, refs: &[TargetRef], node: &str) -> bool {
        refs.iter()
            .any(|reference| self.target_nodes(reference).contains(node))
    }

    fn method(&self, node: &str) -> Option<&MethodFact> {
        let (owner, signature) = node.split_once('#')?;
        self.project
            .class(owner)?
            .methods
            .iter()
            .find(|method| method.signature() == signature)
    }

    /// Builds the edge index for one source granularity, once.
    fn ensure_index(&mut self, target_type: TargetType) {
        let Some(slot) = self.index.slot(target_type) else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, edge) in self.project.edges.iter().enumerate() {
            let Some(node) = source_node_of(self.project, target_type, edge) else {
                continue;
            };
            map.entry(node).or_default().push(index);
        }
        *slot = Some(map);
    }

    /// Resolves a rule's dependency entries into target sets, once per rule.
    /// Whether a written type satisfies a type value.
    ///
    /// A type value is either a literal type name (`java.util.List`) or the name of a
    /// class target (`do-class`). The second form is what makes "must not return a `*DO`"
    /// one rule instead of a list of class names: the target answers which names count.
    /// Foreign types have no project node, so they stay literal.
    fn type_value_matches(&mut self, written: &str, value: &TypeValue) -> bool {
        let reference = TargetRef::Named(value.0.clone());
        let is_target = matches!(
            self.config.targets.get(&value.0).map(Target::target_type),
            Some(TargetType::Class)
        );
        if !is_target {
            return type_matches(written, value);
        }
        let nodes = self.target_nodes(&reference);
        nodes.iter().any(|node| {
            let fqn = self
                .project
                .class(node)
                .map_or(node.as_str(), |class| class.fqn.as_str());
            type_matches(fqn, &TypeValue(written.to_string()))
                || type_matches(written, &TypeValue(fqn.to_string()))
        })
    }

    /// Whether a method's return type, generics included, satisfies a type value.
    fn method_returns(&mut self, method: &MethodFact, value: &TypeValue) -> bool {
        let mut written: Vec<String> = method.return_type_arguments.clone();
        if let Some(return_type) = &method.return_type {
            written.push(return_type.clone());
        }
        written
            .iter()
            .any(|name| self.type_value_matches(name, value))
    }

    fn resolve_dependencies(&mut self, dependencies: &[TargetRef]) -> Vec<Resolved> {
        let mut resolved = Vec::new();
        for reference in dependencies {
            let Some(target_type) = self.target_type(reference) else {
                continue;
            };
            resolved.push(Resolved {
                target_type,
                nodes: self.target_nodes(reference),
            });
        }
        resolved
    }

    fn evaluate_dependencies(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        dependencies: &[TargetRef],
        forbidden: bool,
    ) {
        self.ensure_index(target_type);
        let resolved = self.resolve_dependencies(dependencies);
        let mut violations: Vec<(usize, String)> = Vec::new();
        {
            let index = self.index.get(target_type);
            for node in nodes {
                let Some(candidates) = index.and_then(|map| map.get(node)) else {
                    continue;
                };
                for &position in candidates {
                    let edge = &self.project.edges[position];
                    // A module never depends on itself: intra-module references are
                    // not architecture dependencies. Without this, a module rule such
                    // as `domain-module notDependOn domain-module` would flag every
                    // reference between two classes of the same module.
                    if target_type == TargetType::Module
                        && self
                            .project
                            .class(&edge.to)
                            .is_none_or(|class| class.module == *node)
                    {
                        // Same module: not a dependency. Outside the project: there is
                        // no module to compare, and `dependOnlyOn` is about project
                        // modules, so a library reference must not count as a violation.
                        continue;
                    }
                    // `dependOnlyOn` describes the project's own architecture; JDK
                    // and language runtime types are not something every rule should
                    // list. Explicit `notDependOn` rules still see them.
                    if !forbidden && is_platform_dependency(&edge.to) {
                        continue;
                    }
                    let matched = resolved
                        .iter()
                        .any(|entry| self.edge_in_target(edge, entry));
                    if (forbidden && matched) || (!forbidden && !matched) {
                        let (verb, relation) = if forbidden {
                            ("must not depend on", "forbidden dependency")
                        } else {
                            ("depends on a target outside", "dependency not allowed")
                        };
                        violations.push((position, format!("{verb} `{}` ({relation})", edge.to)));
                    }
                }
            }
        }
        for (position, message) in violations {
            let edge = self.project.edges[position].clone();
            self.push_edge(rule, &edge, message);
        }
    }

    fn edge_in_target(&self, edge: &Edge, resolved: &Resolved) -> bool {
        let target_node = match resolved.target_type {
            TargetType::Class => edge.to.clone(),
            TargetType::Package => self.project.package_of_type(&edge.to),
            TargetType::Module => self
                .project
                .class(&edge.to)
                .map_or_else(String::new, |class| class.module.clone()),
            TargetType::Method => return false,
        };
        resolved.nodes.contains(&target_node)
    }

    fn evaluate_annotations(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        annotations: &[String],
        negated: bool,
    ) {
        for node in nodes {
            let present = match target_type {
                TargetType::Class => self
                    .project
                    .class(node)
                    .is_some_and(|class| has_annotations(&class.annotations, annotations)),
                TargetType::Method => self
                    .method(node)
                    .is_some_and(|method| has_annotations(&method.annotations, annotations)),
                TargetType::Module | TargetType::Package => false,
            };
            if present == negated {
                self.push_node(
                    rule,
                    target_type,
                    node,
                    if negated {
                        format!("must not be annotated with one of {annotations:?}")
                    } else {
                        format!("must be annotated with one of {annotations:?}")
                    },
                );
            }
        }
    }

    fn evaluate_annotation_argument(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        argument: &crate::model::AnnotationArgument,
    ) {
        for node in nodes {
            let annotations: Option<&[AnnotationFact]> = match target_type {
                TargetType::Class => self
                    .project
                    .class(node)
                    .map(|class| class.annotations.as_slice()),
                TargetType::Method => self
                    .method(node)
                    .map(|method| method.annotations.as_slice()),
                TargetType::Module | TargetType::Package => None,
            };
            let Some(annotations) = annotations else {
                continue;
            };
            let matches = annotations.iter().any(|annotation| {
                annotation.name == argument.annotation
                    && annotation.raw_arguments.as_deref().is_some_and(|raw| {
                        normalize(raw).contains(&normalize(&argument.name))
                            && normalize(raw).contains(&normalize(&argument.value))
                    })
            });
            if !matches {
                self.push_node(
                    rule,
                    target_type,
                    node,
                    format!(
                        "annotation {} must have {} = {}",
                        argument.annotation, argument.name, argument.value
                    ),
                );
            }
        }
    }

    fn evaluate_extend(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        supertype: &TypeValue,
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node) else {
                continue;
            };
            let extends = class.extends.clone();
            let satisfies = match extends {
                Some(name) => self.type_value_matches(&name, supertype),
                None => false,
            };
            if !satisfies {
                self.push_node(
                    rule,
                    target_type,
                    node,
                    format!("must extend {}", supertype.0),
                );
            }
        }
    }

    fn evaluate_implement(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        supertypes: &[TypeValue],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node) else {
                continue;
            };
            let implemented = class.implements.clone();
            let mut satisfies = true;
            for supertype in supertypes {
                let found = implemented
                    .iter()
                    .any(|name| self.type_value_matches(name, supertype));
                if !found {
                    satisfies = false;
                }
            }
            if !satisfies {
                self.push_node(
                    rule,
                    target_type,
                    node,
                    "does not implement all required interfaces".to_string(),
                );
            }
        }
    }

    fn evaluate_exist(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        exist: bool,
    ) {
        if exist == nodes.is_empty() {
            if exist {
                self.push_root(rule, "target matches no node");
            } else {
                for node in nodes {
                    self.push_node(rule, target_type, node, "target must not exist".to_string());
                }
            }
        }
    }

    fn evaluate_all_members(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        predicates: &[MemberPredicate],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node).cloned() else {
                continue;
            };
            for method in &class.methods {
                if !matches_member(
                    MemberKind::Method,
                    &method.name,
                    &method.annotations,
                    &method.modifiers,
                    predicates,
                ) {
                    self.push_method(rule, &class, method, "member does not satisfy allMembers");
                }
            }
            for field in &class.fields {
                if !matches_member(
                    MemberKind::Field,
                    &field.name,
                    &field.annotations,
                    &field.modifiers,
                    predicates,
                ) {
                    self.push_field(rule, &class, field, "member does not satisfy allMembers");
                }
            }
        }
    }

    fn evaluate_all_methods(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        predicates: &[MethodPredicate],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node).cloned() else {
                continue;
            };
            let class_node = self.project.class_node_for(&class);
            for method in &class.methods {
                let method_id = method.id_for(&class_node);
                if !predicates
                    .iter()
                    .all(|predicate| self.matches_method_predicate(method, &method_id, predicate))
                {
                    self.push_method(rule, &class, method, "method does not satisfy allMethods");
                }
            }
        }
    }

    fn evaluate_all_methods_where(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        match_: &[MethodPredicate],
        must: &[Constraint],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node).cloned() else {
                continue;
            };
            let class_node = self.project.class_node_for(&class);
            for method in &class.methods {
                let method_id = method.id_for(&class_node);
                let matches = match_
                    .iter()
                    .all(|predicate| self.matches_method_predicate(method, &method_id, predicate));
                if !matches {
                    continue;
                }
                let mut single = BTreeSet::new();
                single.insert(method_id);
                self.evaluate_constraints(rule, TargetType::Method, &single, must);
            }
        }
    }

    fn evaluate_not_delegates_to(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        spec: &DelegationSpec,
    ) {
        if target_type != TargetType::Method {
            return;
        }
        let resolved = self.resolve_dependencies(&spec.targets);
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            let Some(delegation) = method.delegation.as_ref() else {
                continue;
            };
            if delegation.is_void && !spec.allow_void {
                continue;
            }
            if !spec.prefixes.is_empty()
                && !spec
                    .prefixes
                    .iter()
                    .any(|prefix| delegation.callee.starts_with(prefix))
            {
                continue;
            }
            if !delegation.leading_calls.iter().all(|receiver| {
                spec.guards
                    .iter()
                    .any(|guard| guard_matches(guard, receiver))
            }) {
                continue;
            }
            let Some(class) = self.project.class(&method.owner).cloned() else {
                continue;
            };
            let Some(written) = receiver_type(&class, &method, &delegation.receiver) else {
                continue;
            };
            let Some(fqn) = self.project.resolve_class(&written, &class.fqn) else {
                continue;
            };
            if !resolved
                .iter()
                .any(|entry| self.class_in_target(&fqn, entry))
            {
                continue;
            }
            self.push_method(
                rule,
                &class,
                &method,
                format!(
                    "Method '{}' only delegates to {}.{}(); callers can call the target directly and this wrapper can be removed.",
                    method.name, delegation.receiver, delegation.callee
                ),
            );
        }
    }

    fn evaluate_not_returns_null(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            let literal_null = method
                .returns
                .iter()
                .any(|returned| matches!(returned, ReturnKind::Null));
            let flow = self
                .project
                .method_return_nullness
                .get(&method.id())
                .copied();
            let reason = match flow {
                Some(ReturnNullness::Null) => Some("returns null"),
                Some(ReturnNullness::MaybeNull) => Some("may return null"),
                Some(ReturnNullness::NonNull | ReturnNullness::Unknown) | None if literal_null => {
                    Some("returns null")
                }
                Some(ReturnNullness::NonNull | ReturnNullness::Unknown) | None => None,
            };
            let Some(reason) = reason else {
                continue;
            };
            if let Some(class) = self.project.class(&method.owner).cloned() {
                self.push_method(
                    rule,
                    &class,
                    &method,
                    format!(
                        "Method '{}' {reason}; this target must not return null",
                        method.name
                    ),
                );
            }
        }
    }

    fn class_in_target(&self, fqn: &str, resolved: &Resolved) -> bool {
        let node = match resolved.target_type {
            TargetType::Class => fqn,
            TargetType::Package => {
                let package = self.project.package_of_type(fqn);
                return !package.is_empty() && resolved.nodes.contains(&package);
            }
            TargetType::Module => {
                return self
                    .project
                    .class(fqn)
                    .is_some_and(|class| resolved.nodes.contains(&class.module));
            }
            TargetType::Method => return false,
        };
        resolved.nodes.contains(node)
    }

    fn evaluate_field_types(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        specs: &[FieldTypeSpec],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node).cloned() else {
                continue;
            };
            for spec in specs {
                for field in &class.fields {
                    if field.name != spec.name {
                        continue;
                    }
                    let written = field.type_name.as_deref().unwrap_or("<untyped>");
                    let type_matches_spec = spec
                        .types
                        .iter()
                        .any(|expected| type_matches(written, expected));
                    let kind_matches_spec = spec.kind.is_some_and(|kind| {
                        self.project
                            .resolve_class(written, &class.fqn)
                            .and_then(|fqn| self.project.class(&fqn))
                            .is_some_and(|resolved| resolved.kind == ast_kind(kind))
                    });
                    if type_matches_spec || kind_matches_spec {
                        continue;
                    }
                    let expected = if let Some(kind) = spec.kind {
                        format!("{kind:?}").to_ascii_lowercase()
                    } else {
                        spec.types
                            .iter()
                            .map(|value| value.0.as_str())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    };
                    self.push_field(
                        rule,
                        &class,
                        field,
                        format!(
                            "field `{}` must be {expected} (found `{written}`)",
                            field.name
                        ),
                    );
                }
            }
        }
    }

    fn evaluate_returns_constant_of(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        spec: &ConstantSpec,
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            if method.returns.is_empty() {
                continue;
            }
            let mut bad = false;
            for returned in &method.returns {
                if self.return_is_constant(&method.owner, returned, spec) {
                    continue;
                }
                bad = true;
            }
            if bad && let Some(class) = self.project.class(&method.owner).cloned() {
                self.push_method(
                    rule,
                    &class,
                    &method,
                    "return value is not one of the accepted constants",
                );
            }
        }
    }

    fn return_is_constant(
        &mut self,
        owner: &str,
        returned: &ReturnKind,
        spec: &ConstantSpec,
    ) -> bool {
        match returned {
            ReturnKind::Null => spec.or_null,
            ReturnKind::Identifier(name) => {
                let owners = self.constant_owners_for_identifier(owner, name);
                owners
                    .iter()
                    .any(|candidate| self.owner_is_accepted(candidate, spec))
            }
            ReturnKind::Member {
                owner: written,
                member,
            } => {
                let resolved = self.project.resolve_class(written, owner);
                match resolved {
                    Some(fqn) => {
                        self.project.is_static_final_field(&fqn, member)
                            && self.owner_is_accepted(&fqn, spec)
                    }
                    // A qualified access on a type the project does not index: accept it
                    // only when every constant is acceptable, because `static final`
                    // cannot be verified for a foreign owner.
                    None => spec.from.iter().any(|name| name == "any"),
                }
            }
            ReturnKind::Literal | ReturnKind::Other => false,
        }
    }

    /// Every class a bare identifier could have been declared in: the enclosing class,
    /// its ancestors, and the owner named by a static import.
    fn constant_owners_for_identifier(&self, owner: &str, name: &str) -> Vec<String> {
        let mut owners = Vec::new();
        if self.project.is_static_final_field(owner, name) {
            owners.push(owner.to_string());
        }
        for ancestor in self.project.ancestors(owner) {
            if self.project.is_static_final_field(&ancestor, name) {
                owners.push(ancestor);
            }
        }
        if let Some(imported) = self.project.static_import_owner(owner, name) {
            owners.push(imported);
        }
        owners
    }

    fn owner_is_accepted(&mut self, owner: &str, spec: &ConstantSpec) -> bool {
        for name in &spec.from {
            if name == "any" {
                return true;
            }
            let reference = TargetRef::Named(name.clone());
            let nodes = self.target_nodes(&reference);
            let found = nodes
                .iter()
                .any(|node| type_matches(node, &TypeValue(owner.to_string())));
            if found {
                return true;
            }
        }
        false
    }

    fn evaluate_all_fields(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        predicates: &[FieldPredicate],
    ) {
        if target_type != TargetType::Class {
            return;
        }
        for node in nodes {
            let Some(class) = self.project.class(node).cloned() else {
                continue;
            };
            for field in &class.fields {
                if !predicates
                    .iter()
                    .all(|predicate| matches_field_predicate(field, predicate))
                {
                    self.push_field(rule, &class, field, "field does not satisfy allFields");
                }
            }
        }
    }

    fn evaluate_method_signature(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        type_name: &TypeValue,
        negated: bool,
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            let matches = self.method_returns(&method, type_name);
            if matches == negated {
                let class = self.project.class(&method.owner).cloned();
                if let Some(class) = class {
                    self.push_method(
                        rule,
                        &class,
                        &method,
                        if negated {
                            "return type must not match".to_string()
                        } else {
                            format!("return type must be {}", type_name.0)
                        },
                    );
                }
            }
        }
    }

    fn evaluate_method_signature_not(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        type_names: &[TypeValue],
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            let bad = type_names
                .iter()
                .any(|type_name| self.method_returns(&method, type_name));
            if bad && let Some(class) = self.project.class(&method.owner).cloned() {
                self.push_method(rule, &class, &method, "return type is forbidden");
            }
        }
    }

    fn evaluate_all_params(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        predicates: &[crate::model::ParamPredicate],
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            for parameter in &method.parameters {
                if !predicates
                    .iter()
                    .all(|predicate| matches_param_predicate(parameter, predicate))
                    && let Some(class) = self.project.class(&method.owner).cloned()
                {
                    self.push_method(
                        rule,
                        &class,
                        &method,
                        "parameter does not satisfy allParams",
                    );
                }
            }
        }
    }

    fn evaluate_visibility(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        visibility: Visibility,
    ) {
        if target_type != TargetType::Method {
            return;
        }
        for node in nodes {
            let Some(method) = self.method(node).cloned() else {
                continue;
            };
            let expected = match visibility {
                Visibility::Public => "public",
                Visibility::Protected => "protected",
                Visibility::Private => "private",
                Visibility::PackagePrivate => "",
            };
            let actual = if method.modifiers.iter().any(|modifier| modifier == "public") {
                "public"
            } else if method
                .modifiers
                .iter()
                .any(|modifier| modifier == "protected")
            {
                "protected"
            } else if method
                .modifiers
                .iter()
                .any(|modifier| modifier == "private")
            {
                "private"
            } else {
                ""
            };
            if actual != expected
                && let Some(class) = self.project.class(&method.owner).cloned()
            {
                self.push_method(rule, &class, &method, "method visibility does not match");
            }
        }
    }

    fn evaluate_children(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        children: &[String],
    ) {
        if target_type != TargetType::Module {
            return;
        }
        let allowed: BTreeSet<String> = children
            .iter()
            .flat_map(|name| {
                self.config
                    .targets
                    .get(name)
                    .map_or_else(BTreeSet::new, |target| self.evaluate_target(target))
            })
            .collect();
        for node in nodes {
            let Some(module) = self.project.modules.get(node) else {
                continue;
            };
            for child in &module.children {
                if !allowed.contains(child) {
                    self.push_root(
                        rule,
                        format!("module `{node}` has an unexpected child `{child}`"),
                    );
                }
            }
        }
    }

    fn evaluate_counts(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        counts: &BTreeMap<String, Count>,
    ) {
        if target_type != TargetType::Module {
            return;
        }
        for node in nodes {
            let Some(module) = self.project.modules.get(node) else {
                continue;
            };
            for (name, count) in counts {
                let Some(target) = self.config.targets.get(name) else {
                    continue;
                };
                let set = self.evaluate_target(target);
                let actual = module
                    .children
                    .iter()
                    .filter(|child| set.contains(*child))
                    .count();
                if !count_matches(*count, actual) {
                    self.push_root(
                        rule,
                        format!("module `{node}` has {actual} `{name}` children"),
                    );
                }
            }
        }
    }

    fn evaluate_acyclic(
        &mut self,
        rule: &Rule,
        target_type: TargetType,
        nodes: &BTreeSet<String>,
        acyclic: bool,
    ) {
        if target_type != TargetType::Module || !acyclic {
            return;
        }
        let mut adjacency: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for edge in &self.project.edges {
            let Some(source) = self.project.class(&edge.from) else {
                continue;
            };
            let Some(target) = self.project.class(&edge.to) else {
                continue;
            };
            if source.module != target.module {
                adjacency
                    .entry(source.module.clone())
                    .or_default()
                    .insert(target.module.clone());
            }
        }
        let mut visited = BTreeSet::new();
        let mut stack = Vec::new();
        for node in nodes {
            self.detect_cycle(node, &adjacency, &mut visited, &mut stack, rule);
        }
    }

    fn detect_cycle(
        &mut self,
        node: &str,
        adjacency: &BTreeMap<String, BTreeSet<String>>,
        visited: &mut BTreeSet<String>,
        stack: &mut Vec<String>,
        rule: &Rule,
    ) {
        if stack.iter().any(|item| item == node) {
            self.push_root(rule, format!("module cycle contains `{node}`"));
            return;
        }
        if !visited.insert(node.to_string()) {
            return;
        }
        stack.push(node.to_string());
        if let Some(next) = adjacency.get(node) {
            for child in next {
                self.detect_cycle(child, adjacency, visited, stack, rule);
            }
        }
        stack.pop();
    }

    fn push_root(&mut self, rule: &Rule, message: impl Into<String>) {
        self.findings.push(ArchFinding {
            path: self.project.root.clone(),
            span: Span::empty(0),
            rule: rule.id.clone(),
            severity: severity(rule.severity),
            message: message.into(),
            help: rule.because.clone(),
        });
    }

    fn push_node(&mut self, rule: &Rule, target_type: TargetType, node: &str, message: String) {
        let (path, span) = self.node_location(target_type, node);
        if Self::is_excepted(rule, node) {
            return;
        }
        self.findings.push(ArchFinding {
            path,
            span,
            rule: rule.id.clone(),
            severity: severity(rule.severity),
            message,
            help: rule.because.clone(),
        });
    }

    fn push_edge(&mut self, rule: &Rule, edge: &Edge, message: String) {
        if Self::is_excepted(rule, &edge.from) {
            return;
        }
        self.findings.push(ArchFinding {
            path: edge.path.clone(),
            span: edge.span,
            rule: rule.id.clone(),
            severity: severity(rule.severity),
            message,
            help: rule.because.clone(),
        });
    }

    fn push_method(
        &mut self,
        rule: &Rule,
        class: &ClassFact,
        method: &MethodFact,
        message: impl Into<String>,
    ) {
        if Self::is_excepted(rule, &class.fqn) {
            return;
        }
        let (path, span) = self.class_location(&class.fqn, method.span);
        self.findings.push(ArchFinding {
            path,
            span,
            rule: rule.id.clone(),
            severity: severity(rule.severity),
            message: message.into(),
            help: rule.because.clone(),
        });
    }

    fn push_field(
        &mut self,
        rule: &Rule,
        class: &ClassFact,
        field: &FieldFact,
        message: impl Into<String>,
    ) {
        if Self::is_excepted(rule, &class.fqn) {
            return;
        }
        let (path, span) = self.class_location(&class.fqn, field.span);
        self.findings.push(ArchFinding {
            path,
            span,
            rule: rule.id.clone(),
            severity: severity(rule.severity),
            message: message.into(),
            help: rule.because.clone(),
        });
    }

    fn node_location(&self, target_type: TargetType, node: &str) -> (PathBuf, Span) {
        match target_type {
            TargetType::Class => self.project.class(node).map_or_else(
                || (self.project.root.clone(), Span::empty(0)),
                |class| self.class_location_node(node, class.span),
            ),
            TargetType::Method => self.method(node).map_or_else(
                || (self.project.root.clone(), Span::empty(0)),
                |method| self.class_location(&method.owner, method.span),
            ),
            TargetType::Package => self
                .project
                .classes
                .values()
                .find(|class| class.package.as_deref().unwrap_or("(default)") == node)
                .map_or_else(
                    || (self.project.root.clone(), Span::empty(0)),
                    |class| self.class_location(&class.fqn, class.span),
                ),
            TargetType::Module => self
                .project
                .classes
                .values()
                .find(|class| class.module == node)
                .map_or_else(
                    || (self.project.root.clone(), Span::empty(0)),
                    |class| self.class_location(&class.fqn, class.span),
                ),
        }
    }

    fn class_location(&self, class: &str, span: Span) -> (PathBuf, Span) {
        self.project.path_for_class(class).map_or_else(
            || (self.project.root.clone(), span),
            |path| (path.to_path_buf(), span),
        )
    }

    fn class_location_node(&self, node: &str, span: Span) -> (PathBuf, Span) {
        if let Some(class) = self.project.class(node) {
            self.project.path_for_class_id(&class.id()).map_or_else(
                || (self.project.root.clone(), span),
                |path| (path.to_path_buf(), span),
            )
        } else {
            self.class_location(node, span)
        }
    }

    fn is_excepted(rule: &Rule, node: &str) -> bool {
        rule.except.iter().any(|excluded| excluded == node)
    }
}

fn severity(severity: ArchSeverity) -> Severity {
    match severity {
        ArchSeverity::Error => Severity::Error,
        ArchSeverity::Warn => Severity::Warning,
    }
}

fn ast_kind(kind: ClassKind) -> groovylint_syntax::ast::ClassKind {
    match kind {
        ClassKind::Class => groovylint_syntax::ast::ClassKind::Class,
        ClassKind::Interface => groovylint_syntax::ast::ClassKind::Interface,
        ClassKind::Trait => groovylint_syntax::ast::ClassKind::Trait,
        ClassKind::Enum => groovylint_syntax::ast::ClassKind::Enum,
        ClassKind::Annotation => groovylint_syntax::ast::ClassKind::Annotation,
        ClassKind::Record => groovylint_syntax::ast::ClassKind::Record,
    }
}

fn modifier_name(modifier: crate::model::Modifier) -> String {
    match modifier {
        crate::model::Modifier::Static => "static",
        crate::model::Modifier::Public => "public",
        crate::model::Modifier::Protected => "protected",
        crate::model::Modifier::Private => "private",
        crate::model::Modifier::Abstract => "abstract",
        crate::model::Modifier::Final => "final",
    }
    .to_string()
}

/// Matches a package pattern, where a trailing `.**` includes the package itself.
///
/// `com.acme.domain.**` is how a rule says "this package and everything below it";
/// compiling it to `.*` alone silently excluded `com.acme.domain` and reported every
/// class of the package the rule was written to protect.
fn matches_package(pattern: &str, package: &str) -> bool {
    if glob(pattern, package) {
        return true;
    }
    match pattern.strip_suffix(".**") {
        Some(prefix) => glob(prefix, package),
        None => false,
    }
}

fn matches_name(patterns: &PatternList, name: &str) -> bool {
    patterns.patterns.iter().any(|pattern| glob(pattern, name))
}

fn matches_regex(pattern: &str, name: &str) -> bool {
    Regex::new(pattern).is_ok_and(|regex| regex.is_match(name))
}

fn glob(pattern: &str, value: &str) -> bool {
    let mut regex = String::from("^");
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    regex.push_str(".*");
                } else {
                    regex.push_str("[^:]*");
                }
            }
            '?' => regex.push('.'),
            '{' => {
                for next in chars.by_ref() {
                    if next == '}' {
                        break;
                    }
                }
                regex.push_str("[^:]*");
            }
            other => regex.push_str(&regex::escape(&other.to_string())),
        }
    }
    regex.push('$');
    Regex::new(&regex).is_ok_and(|regex| regex.is_match(value))
}

/// The node an edge leaves from, at the requested granularity.
fn source_node_of(project: &Project, target_type: TargetType, edge: &Edge) -> Option<String> {
    let class = project.class(&edge.from)?;
    match target_type {
        TargetType::Class => Some(class.fqn.clone()),
        TargetType::Package => Some(
            class
                .package
                .clone()
                .unwrap_or_else(|| "(default)".to_string()),
        ),
        TargetType::Module => Some(class.module.clone()),
        TargetType::Method => None,
    }
}

/// The receiver's declared type: a class field first, then a method parameter.
fn receiver_type(class: &ClassFact, method: &MethodFact, receiver: &str) -> Option<String> {
    if let Some(field) = class.fields.iter().find(|field| field.name == receiver) {
        return field.type_name.clone();
    }
    method
        .parameters
        .iter()
        .find(|parameter| parameter.name == receiver)
        .and_then(|parameter| parameter.type_name.clone())
}

fn guard_matches(guard: &str, receiver: &str) -> bool {
    receiver == guard || receiver.ends_with(&format!(".{guard}"))
}

fn is_platform_dependency(name: &str) -> bool {
    [
        "java.",
        "javax.",
        "jakarta.",
        "groovy.",
        "org.codehaus.groovy.",
        "kotlin.",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

fn type_matches(written: &str, expected: &TypeValue) -> bool {
    written == expected.0
        || written.ends_with(&format!(".{}", expected.0))
        || expected.0.ends_with(&format!(".{written}"))
}

/// Whether any of the expected annotation names is present.
///
/// A configuration names annotations in full; the source usually writes a simple
/// name, so both sides are compared in both forms. Matching only the written name
/// made every fully qualified entry in a config match nothing at all.
fn has_annotations(annotations: &[AnnotationFact], expected: &[String]) -> bool {
    expected.iter().any(|expected| {
        annotations
            .iter()
            .any(|annotation| annotation_matches(annotation, expected))
    })
}

fn annotation_matches(annotation: &AnnotationFact, expected: &str) -> bool {
    if annotation.name == expected {
        return true;
    }
    if let Some(qualified) = &annotation.qualified
        && (qualified == expected || qualified.ends_with(&format!(".{expected}")))
    {
        return true;
    }
    // A config may still name the simple form while the source wrote it in full.
    expected.ends_with(&format!(".{}", annotation.name))
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_whitespace() && !matches!(character, '\'' | '"'))
        .collect()
}

fn matches_member(
    kind: MemberKind,
    name: &str,
    annotations: &[AnnotationFact],
    modifiers: &[String],
    predicates: &[MemberPredicate],
) -> bool {
    predicates.iter().all(|predicate| match predicate {
        MemberPredicate::Name(patterns) => matches_name(patterns, name),
        MemberPredicate::NameMatches(pattern) => matches_regex(pattern, name),
        MemberPredicate::AnnotatedWith(expected) => has_annotations(annotations, expected),
        MemberPredicate::Modifiers(expected) => expected
            .iter()
            .all(|modifier| modifiers.contains(&modifier_name(*modifier))),
        MemberPredicate::Kind(expected) => *expected == kind,
        MemberPredicate::Not(inner) => !matches_member(
            kind,
            name,
            annotations,
            modifiers,
            std::slice::from_ref(inner.as_ref()),
        ),
    })
}

fn matches_field_predicate(field: &FieldFact, predicate: &FieldPredicate) -> bool {
    match predicate {
        FieldPredicate::Name(patterns) => matches_name(patterns, &field.name),
        FieldPredicate::NameMatches(pattern) => matches_regex(pattern, &field.name),
        FieldPredicate::AnnotatedWith(expected) => has_annotations(&field.annotations, expected),
        FieldPredicate::Modifiers(expected) => expected
            .iter()
            .all(|modifier| field.modifiers.contains(&modifier_name(*modifier))),
        FieldPredicate::Type(type_name) => field
            .type_name
            .as_deref()
            .is_some_and(|actual| type_matches(actual, type_name)),
    }
}

fn matches_param_predicate(
    parameter: &ParameterFact,
    predicate: &crate::model::ParamPredicate,
) -> bool {
    match predicate {
        crate::model::ParamPredicate::Name(patterns) => matches_name(patterns, &parameter.name),
        crate::model::ParamPredicate::NameMatches(pattern) => {
            matches_regex(pattern, &parameter.name)
        }
        crate::model::ParamPredicate::AnnotatedWith(expected) => {
            has_annotations(&parameter.annotations, expected)
        }
        crate::model::ParamPredicate::Type(type_name) => parameter
            .type_name
            .as_deref()
            .is_some_and(|actual| type_matches(actual, type_name)),
        crate::model::ParamPredicate::Not(inner) => !matches_param_predicate(parameter, inner),
    }
}

fn count_matches(count: Count, actual: usize) -> bool {
    match count {
        Count::AtLeast(minimum) => actual >= minimum,
        Count::AtMost(maximum) => actual <= maximum,
        Count::Any => true,
        Count::Some => actual > 0,
    }
}
