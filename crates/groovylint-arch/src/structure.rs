//! Binding and evaluation for repeated module structures (`[[structure.group]]`).

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;

use crate::eval::ArchFinding;
use crate::model::{
    ArchConfig, ModulePredicate, ModuleTarget, PatternList, RoleRef, StructureGroup, StructureRole,
    Target, TargetRef,
};
use crate::project::Project;
use groovylint_core::{Severity, Span};

/// Evaluate the declared module structures against a project.
#[must_use]
pub fn check(config: &ArchConfig, project: &Project) -> Vec<ArchFinding> {
    if config.structures.is_empty() {
        return Vec::new();
    }
    let mut binder = Binder::new(config, project);
    binder.bind();
    binder.evaluate_edges();
    binder.findings
}

#[derive(Clone, Debug)]
struct RoleOwner {
    group: String,
    instance: String,
    role: String,
}

struct Binder<'a> {
    config: &'a ArchConfig,
    project: &'a Project,
    groups: BTreeMap<String, BoundGroup>,
    module_roles: BTreeMap<String, Vec<RoleOwner>>,
    modelled: BTreeSet<String>,
    findings: Vec<ArchFinding>,
}

#[derive(Default)]
struct BoundGroup {
    roles: BTreeMap<String, StructureRole>,
    instances: BTreeMap<String, BoundInstance>,
}

#[derive(Default)]
struct BoundInstance {
    roles: BTreeMap<String, BTreeSet<String>>,
}

impl<'a> Binder<'a> {
    fn new(config: &'a ArchConfig, project: &'a Project) -> Self {
        Self {
            config,
            project,
            groups: BTreeMap::new(),
            module_roles: BTreeMap::new(),
            modelled: BTreeSet::new(),
            findings: Vec::new(),
        }
    }

    fn bind(&mut self) {
        for group in &self.config.structures {
            self.bind_group(group);
        }
        self.report_unmodelled();
    }

    fn bind_group(&mut self, group: &StructureGroup) {
        let candidates = self.target_modules(&group.match_target);
        let roles = group
            .roles
            .iter()
            .map(|role| (role.id.clone(), role.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut bound = BoundGroup {
            roles,
            instances: BTreeMap::new(),
        };
        for root_id in candidates {
            let Some(root) = self.project.modules.get(&root_id).cloned() else {
                continue;
            };
            self.modelled.insert(root.id.clone());
            let mut instance = BoundInstance::default();
            let mut valid = true;
            for role in &group.roles {
                let modules = self
                    .project
                    .modules
                    .get(&root.id)
                    .map_or_else(BTreeSet::new, |module| module.children.clone())
                    .into_iter()
                    .filter(|child| self.target_matches(&role.target, child))
                    .collect::<BTreeSet<_>>();
                if role.required && modules.is_empty() {
                    valid = false;
                    self.finding(
                        &root.id,
                        Severity::Warning,
                        format!(
                            "group `{}` instance `{}` is missing required role `{}`",
                            group.id, root.name, role.id
                        ),
                        group.because.as_deref(),
                    );
                }
                if modules.len() > role.max {
                    self.finding(
                        &root.id,
                        Severity::Warning,
                        format!(
                            "group `{}` instance `{}` has {} modules for role `{}`, max is {}",
                            group.id,
                            root.name,
                            modules.len(),
                            role.id,
                            role.max
                        ),
                        group.because.as_deref(),
                    );
                }
                for module in &modules {
                    self.modelled.insert(module.clone());
                    self.module_roles
                        .entry(module.clone())
                        .or_default()
                        .push(RoleOwner {
                            group: group.id.clone(),
                            instance: root.name.clone(),
                            role: role.id.clone(),
                        });
                }
                instance.roles.insert(role.id.clone(), modules);
            }
            if group
                .require_roles
                .iter()
                .any(|role| instance.roles.get(role).is_none_or(BTreeSet::is_empty))
            {
                valid = false;
                self.finding(
                    &root.id,
                    Severity::Warning,
                    format!(
                        "group `{}` candidate `{}` does not satisfy require.roles",
                        group.id, root.name
                    ),
                    group.because.as_deref(),
                );
            }
            if valid {
                bound.instances.insert(root.name.clone(), instance);
            } else {
                // A failed candidate is not an instance. Its child roles may still
                // have been added above; remove those ownership entries.
                for role in instance.roles.values().flatten() {
                    self.module_roles.remove(role);
                }
            }
        }
        self.groups.insert(group.id.clone(), bound);
    }

    fn evaluate_edges(&mut self) {
        for edge in &self.project.edges {
            let Some(source_class) = self.project.class(&edge.from) else {
                continue;
            };
            let Some(source_owner) = self.owner_for(&source_class.module) else {
                continue;
            };
            let Some(target_class) = self.project.class(&edge.to) else {
                // External symbols are outside the structure model.
                continue;
            };
            let Some(target_owner) = self.owner_for(&target_class.module) else {
                continue;
            };
            if self.allowed(source_owner, target_owner) {
                continue;
            }
            self.findings.push(ArchFinding {
                path: edge.path.clone(),
                span: edge.span,
                rule: format!("structure:{}", source_owner.group),
                severity: Severity::Error,
                message: format!(
                    "`{}` ({}) may not depend on `{}` ({}:{})",
                    source_class.fqn,
                    source_owner.role,
                    target_class.fqn,
                    target_owner.group,
                    target_owner.role
                ),
                help: self.role_because(source_owner).or_else(|| {
                    self.config
                        .structures
                        .iter()
                        .find(|group| group.id == source_owner.group)
                        .and_then(|group| group.because.clone())
                }),
            });
        }
    }

    fn role_because(&self, owner: &RoleOwner) -> Option<String> {
        self.groups
            .get(&owner.group)
            .and_then(|group| group.roles.get(&owner.role))
            .and_then(|role| role.because.clone())
    }

    fn allowed(&self, source: &RoleOwner, target: &RoleOwner) -> bool {
        let Some(group) = self.groups.get(&source.group) else {
            return false;
        };
        let Some(role) = group.roles.get(&source.role) else {
            return false;
        };
        role.depends.iter().any(|dependency| match dependency {
            RoleRef::Self_(role) => {
                source.group == target.group
                    && source.instance == target.instance
                    && *role == target.role
            }
            RoleRef::Peer(role) => {
                source.group == target.group
                    && source.instance != target.instance
                    && *role == target.role
            }
            RoleRef::Group(group, role) => target.group == *group && target.role == *role,
        })
    }

    fn owner_for(&self, module: &str) -> Option<&RoleOwner> {
        self.module_roles
            .get(module)
            .and_then(|owners| owners.first())
    }

    fn report_unmodelled(&mut self) {
        for module in self.project.modules.values() {
            if self.modelled.contains(&module.id) {
                continue;
            }
            self.finding(
                &module.id,
                Severity::Warning,
                format!(
                    "module `{}` is not claimed by any structure.group",
                    module.id
                ),
                None,
            );
        }
    }

    fn target_modules(&self, reference: &TargetRef) -> BTreeSet<String> {
        self.project
            .module_ids()
            .into_iter()
            .filter(|module| self.target_ref_matches(reference, module))
            .collect()
    }

    fn target_matches(&self, target: &str, module: &str) -> bool {
        self.config
            .targets
            .get(target)
            .is_some_and(|target| self.target_matches_spec(target, module))
    }

    fn target_ref_matches(&self, reference: &TargetRef, module: &str) -> bool {
        match reference {
            TargetRef::Named(name) => self.target_matches(name, module),
            TargetRef::Inline(target) => self.target_matches_spec(target, module),
        }
    }

    fn target_matches_spec(&self, target: &Target, module: &str) -> bool {
        match target {
            Target::Module(target) => self.matches_module(target, module),
            _ => false,
        }
    }

    fn matches_module(&self, target: &ModuleTarget, module: &str) -> bool {
        let Some(fact) = self.project.modules.get(module) else {
            return false;
        };
        target.predicates.iter().all(|predicate| match predicate {
            ModulePredicate::Name(patterns) => matches_name(patterns, &fact.name),
            ModulePredicate::NameMatches(pattern) => matches_regex(pattern, &fact.name),
            ModulePredicate::Path(patterns) => matches_name(patterns, &fact.id),
            ModulePredicate::AnyOf(refs) => refs
                .iter()
                .any(|reference| self.target_ref_matches(reference, module)),
            ModulePredicate::Not(inner) => !self.matches_module(inner, module),
        })
    }

    fn finding(&mut self, module: &str, severity: Severity, message: String, help: Option<&str>) {
        let (path, span) = self.module_location(module);
        self.findings.push(ArchFinding {
            path,
            span,
            rule: "structure".to_string(),
            severity,
            message,
            help: help.map(ToString::to_string),
        });
    }

    fn module_location(&self, module: &str) -> (std::path::PathBuf, Span) {
        if let Some(class) = self
            .project
            .classes
            .values()
            .find(|class| class.module == module)
            && let Some(path) = self.project.path_for_class(&class.fqn)
        {
            return (path.to_path_buf(), class.span);
        }
        (self.project.root.clone(), Span::empty(0))
    }
}

fn matches_name(patterns: &PatternList, value: &str) -> bool {
    patterns.patterns.iter().any(|pattern| glob(pattern, value))
}

fn matches_regex(pattern: &str, value: &str) -> bool {
    Regex::new(pattern).is_ok_and(|regex| regex.is_match(value))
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
