//! Fact plan derived from an architecture configuration.
//!
//! The plan itself lives in `groovylint-semantics`, which has no idea what an
//! architecture rule is. Deciding which fact categories a configuration needs
//! is architecture knowledge, so it lives here.

use groovylint_semantics::FactPlan;

use crate::model::{ArchConfig, ClassPredicate, Constraint, MethodPredicate, Target, TargetRef};

/// Derives a plan from targets and constraints.
#[must_use]
pub fn fact_plan(config: &ArchConfig) -> FactPlan {
    let mut plan = FactPlan::default();
    for target in config.targets.values() {
        plan = plan.union(target_requirements(target));
    }
    for rule in &config.rules {
        plan = plan.union(rule_target_requirements(&rule.target, config));
        for constraint in &rule.must.constraints {
            plan = plan.union(constraint_requirements(constraint));
        }
    }
    if !config.structures.is_empty() {
        plan = plan
            .union(FactPlan::CLASSES)
            .union(FactPlan::TYPE_REFS)
            .union(FactPlan::IMPORTS);
    }
    plan
}

fn rule_target_requirements(reference: &TargetRef, config: &ArchConfig) -> FactPlan {
    match reference {
        TargetRef::Named(name) => config
            .targets
            .get(name)
            .map_or_else(FactPlan::default, target_requirements),
        TargetRef::Inline(target) => target_requirements(target),
    }
}

fn target_requirements(target: &Target) -> FactPlan {
    match target {
        Target::Module(_) => FactPlan::default(),
        Target::Package(_) => FactPlan::CLASSES,
        Target::Class(target) => {
            let mut plan = FactPlan::CLASSES;
            for predicate in &target.predicates {
                if matches!(predicate, ClassPredicate::AnnotatedWith(_)) {
                    plan = plan.union(FactPlan::ANNOTATIONS);
                }
            }
            plan
        }
        Target::Method(target) => {
            let mut plan = FactPlan::METHODS.union(FactPlan::CLASSES);
            for predicate in &target.predicates {
                match predicate {
                    MethodPredicate::AnnotatedWith(_) => {
                        plan = plan.union(FactPlan::ANNOTATIONS);
                    }
                    MethodPredicate::ParamCount(_) => {
                        plan = plan.union(FactPlan::PARAMS);
                    }
                    _ => {}
                }
            }
            plan
        }
    }
}

fn constraint_requirements(constraint: &Constraint) -> FactPlan {
    match constraint {
        Constraint::DependOnlyOn(_) | Constraint::NotDependOn(_) => FactPlan::IMPORTS
            .union(FactPlan::TYPE_REFS)
            .union(FactPlan::CLASSES),
        Constraint::AnnotatedWith(_)
        | Constraint::NotAnnotatedWith(_)
        | Constraint::AnnotationArgument(_) => FactPlan::ANNOTATIONS,
        Constraint::Extend(_) | Constraint::Implement(_) | Constraint::Exist(_) => {
            FactPlan::CLASSES
        }
        Constraint::AllMembers(_) => FactPlan::CLASSES
            .union(FactPlan::METHODS)
            .union(FactPlan::FIELDS)
            .union(FactPlan::ANNOTATIONS)
            .union(FactPlan::PARAMS),
        Constraint::AllMethods(_) => FactPlan::METHODS
            .union(FactPlan::ANNOTATIONS)
            .union(FactPlan::PARAMS),
        Constraint::AllFields(_) | Constraint::FieldType(_) => {
            FactPlan::FIELDS.union(FactPlan::ANNOTATIONS)
        }
        Constraint::NotDelegatesTo(_) => FactPlan::METHODS
            .union(FactPlan::CLASSES)
            .union(FactPlan::FIELDS)
            .union(FactPlan::IMPORTS),
        Constraint::NotReturnsNull => FactPlan::METHODS.union(FactPlan::CLASSES),
        Constraint::RawReturnType(_)
        | Constraint::NotRawReturnType(_)
        | Constraint::Visibility(_) => FactPlan::METHODS,
        // Resolving a bare identifier to a `static final` field needs the fields of the
        // class and of its ancestors, plus the static imports of the file.
        Constraint::ReturnsConstantOf(_) => FactPlan::METHODS
            .union(FactPlan::FIELDS)
            .union(FactPlan::CLASSES)
            .union(FactPlan::IMPORTS),
        Constraint::AllMethodsWhere { match_, must } => {
            let mut plan = FactPlan::METHODS
                .union(FactPlan::ANNOTATIONS)
                .union(FactPlan::PARAMS)
                .union(FactPlan::IMPORTS);
            for predicate in match_ {
                if matches!(predicate, MethodPredicate::AnnotatedWith(_)) {
                    plan = plan.union(FactPlan::ANNOTATIONS);
                }
                if matches!(predicate, MethodPredicate::ParamCount(_)) {
                    plan = plan.union(FactPlan::PARAMS);
                }
            }
            for constraint in must {
                plan = plan.union(constraint_requirements(constraint));
            }
            plan
        }
        Constraint::AllParams(_) => FactPlan::METHODS
            .union(FactPlan::PARAMS)
            .union(FactPlan::ANNOTATIONS),
        Constraint::Children(_) | Constraint::Counts(_) => FactPlan::default(),
        Constraint::Acyclic(_) => FactPlan::CLASSES.union(FactPlan::TYPE_REFS),
    }
}
