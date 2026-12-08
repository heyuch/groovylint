use groovylint_arch::{
    ClassKind, ClassPredicate, ClassTarget, Constraint, Count, FieldPredicate, RuleScope, Severity,
    SourceSet, Target, TargetRef, TargetType, parse,
};

const CONFIG: &str = r#"
version = 1

[project]
severity = "warn"

[targets]
domain-module   = { type = "module", name = "*-domain" }
adapter-module  = { type = "module", name = "*-adapter" }
domain-class    = { type = "class", in = "domain-module" }
domain-service  = { type = "class", in = "domain-module", name = ["*Service", "*ServiceImpl"], not = { kind = "interface" } }
repository      = { type = "class", in = "domain-module", name = "*Repository" }
repository-query = { type = "method", in = "repository", name = "query*" }
domain-api      = { type = "package", in = "domain-module", name = "**.domain.**.api" }
domain-api-class = { type = "class", in = "domain-api" }
web             = { type = "package", name = "org.springframework.web.**" }

[[rule]]
id = "domain-dependencies"
target = "domain-class"
because = "domain only depends on itself"

[rule.must]
dependOnlyOn = ["domain-module"]
notDependOn = ["web"]

[[rule]]
id = "service-placement"
target = "domain-service"
severity = "warn"
on = "test"

[rule.must]
notAnnotatedWith = ["Deprecated"]

[[rule]]
id = "repository-query-page"
target = "repository-query"

[rule.must]
rawReturnType = "com.acme.Page"

[[rule]]
id = "module-shape"
target = "domain-module"

[rule.must]
children = ["adapter-module", "domain-module"]
acyclic = true

[rule.must.counts]
"domain-module" = ">=1"
"adapter-module" = "<=1"

[[rule]]
id = "class-shape"
target = "domain-class"

[rule.must]
annotatedWith = ["com.acme.Marker"]

[rule.must.allMembers]
modifiers = ["private"]
"#;

fn class_target<'a>(config: &'a groovylint_arch::ArchConfig, name: &str) -> &'a ClassTarget {
    match &config.targets[name] {
        Target::Class(target) => target,
        other => panic!("expected class target, got {other:?}"),
    }
}

#[test]
fn parses_revised_targets_and_rules() {
    let config = parse(CONFIG).expect("configuration parses");
    assert_eq!(config.version, 1);
    assert_eq!(config.project.severity, Severity::Warn);
    assert_eq!(
        config.targets["domain-class"].target_type(),
        TargetType::Class
    );
    let service = class_target(&config, "domain-service");
    assert!(matches!(service.predicates[1], ClassPredicate::Name(_)));
    assert!(matches!(service.predicates[2], ClassPredicate::Not(_)));
    assert_eq!(
        class_target(&config, "domain-service").predicates[2],
        ClassPredicate::Not(Box::new(ClassTarget {
            predicates: vec![ClassPredicate::Kind(ClassKind::Interface)],
        }))
    );
    assert!(matches!(
        class_target(&config, "domain-class").predicates[0],
        ClassPredicate::In(TargetRef::Named(_))
    ));
    assert_eq!(config.rules.len(), 5);
    assert_eq!(config.rules[0].severity, Severity::Warn);
    assert_eq!(config.rules[1].severity, Severity::Warn);
    assert_eq!(config.rules[1].on, SourceSet::Test);
    assert!(matches!(
        config.rules[2].must.constraints[0],
        Constraint::RawReturnType(_)
    ));
    assert!(
        config.rules[3]
            .must
            .constraints
            .iter()
            .any(|constraint| matches!(constraint, Constraint::Children(_)))
    );
    assert!(
        config.rules[3]
            .must
            .constraints
            .iter()
            .any(|constraint| matches!(constraint, Constraint::Counts(_)))
    );
    assert!(
        config.rules[3]
            .must
            .constraints
            .iter()
            .any(|constraint| matches!(constraint, Constraint::Acyclic(true)))
    );
    assert!(
        config.rules[4]
            .must
            .constraints
            .iter()
            .any(|constraint| matches!(constraint, Constraint::AllMembers(_)))
    );
}

#[test]
fn parses_dependency_targets() {
    let config = parse(CONFIG).expect("configuration parses");
    let Constraint::DependOnlyOn(dependencies) = config.rules[0]
        .must
        .constraints
        .iter()
        .find(|constraint| matches!(constraint, Constraint::DependOnlyOn(_)))
        .expect("expected dependOnlyOn")
    else {
        panic!("expected dependOnlyOn");
    };
    assert_eq!(dependencies.len(), 1);
    assert!(matches!(&dependencies[0], TargetRef::Named(name) if name == "domain-module"));
    assert!(matches!(
        &config.rules[1].must.constraints[0],
        Constraint::NotAnnotatedWith(_)
    ));
}

#[test]
fn rejects_class_contained_by_class() {
    let error = parse(
        r#"
version = 1
[targets]
domain = { type = "class", name = "**" }
service = { type = "class", in = "domain" }
"#,
    )
    .expect_err("class cannot contain class");
    assert!(error.to_string().contains("cannot be contained by"));
}

#[test]
fn parses_all_fields_type_selector() {
    let config = parse(
        r#"
version = 1
[targets]
domain = { type = "class", name = "*" }
[[rule]]
id = "fields"
target = "domain"
[rule.must.allFields]
type = "String"
"#,
    )
    .expect("type is the field member selector");
    let Constraint::AllFields(fields) = &config.rules[0].must.constraints[0] else {
        panic!("expected allFields");
    };
    assert!(matches!(fields[0], FieldPredicate::Type(_)));
}

#[test]
fn rejects_unknown_keys_and_bad_constraints() {
    let error = parse(
        r#"
version = 1
[targets]
domain = { type = "class", nmae = "*" }
"#,
    )
    .expect_err("unknown selector");
    assert!(error.to_string().contains("nmae"));

    let error = parse(
        r#"
version = 1
[targets]
domain = { type = "class", name = "*" }
[[rule]]
id = "bad"
target = "domain"
must = { counts = { domain = ">=1" } }
"#,
    )
    .expect_err("counts on class");
    assert!(error.to_string().contains("not valid"));
}

#[test]
fn rejects_removed_dependency_prefixes_and_visible() {
    let error = parse(
        r#"
version = 1
[targets]
domain-module = { type = "module", name = "*-domain" }
domain-class = { type = "class", in = "domain-module" }
[[rule]]
id = "prefixed"
target = "domain-class"
must = { dependOnlyOn = ["self:domain-module"] }
"#,
    )
    .expect_err("removed prefix");
    assert!(error.to_string().contains("were removed"), "{error}");

    let error = parse(
        r#"
version = 1
[targets]
domain-module = { type = "module", name = "*-domain" }
[[rule]]
id = "still-visible"
target = "domain-module"
must = { visible = ["domain-module"] }
"#,
    )
    .expect_err("visible is gone");
    assert!(error.to_string().contains("unknown constraint"), "{error}");
}

#[test]
fn parses_inline_rule_target() {
    let config = parse(
        r#"
version = 1
[targets]
domain-module = { type = "module", name = "*-domain" }
[[rule]]
id = "inline"
target = { type = "class", in = "domain-module" }
must = { exist = false }
"#,
    )
    .expect("inline target");
    assert!(matches!(config.rules[0].target, TargetRef::Inline(_)));
}

#[test]
fn parses_counts_forms() {
    let config = parse(
        r#"
version = 1
[targets]
m = { type = "module", name = "**" }
d = { type = "module", name = "*-domain" }
a = { type = "module", name = "*-adapter" }
[[rule]]
id = "shape"
target = "m"
must = { counts = { d = ">=1", a = "<=1" } }
"#,
    )
    .expect("counts parse");
    let Constraint::Counts(counts) = &config.rules[0].must.constraints[0] else {
        panic!("counts");
    };
    assert!(matches!(counts["d"], Count::AtLeast(1)));
    assert!(matches!(counts["a"], Count::AtMost(1)));
}

#[test]
fn parses_nested_target_tables() {
    let config = parse(
        r#"
version = 1

[targets.domain-module]
type = "module"
name = "*-domain"

[targets.domain-class]
type = "class"
in = "domain-module"

[targets.domain-service]
type = "class"
in = "domain-module"
name = ["*Service", "*ServiceImpl"]

[targets.domain-service.not]
kind = "interface"
"#,
    )
    .expect("nested target tables");
    assert_eq!(
        config.targets["domain-class"].target_type(),
        TargetType::Class
    );
    let Target::Class(service) = &config.targets["domain-service"] else {
        panic!("expected class");
    };
    assert!(matches!(
        service.predicates.last(),
        Some(ClassPredicate::Not(_))
    ));
}

#[test]
fn derives_a_fact_plan_from_targets_and_constraints() {
    let config = parse(
        r#"
version = 1
[targets.domain-module]
type = "module"
name = "*-domain"
[targets.domain-class]
type = "class"
in = "domain-module"
[[rule]]
id = "deps"
target = "domain-class"
[rule.must]
notDependOn = ["domain-module"]
"#,
    )
    .expect("config");
    let plan = groovylint_arch::fact_plan(&config);
    assert!(plan.contains(groovylint_arch::FactPlan::CLASSES));
    assert!(plan.contains(groovylint_arch::FactPlan::IMPORTS));
    assert!(plan.contains(groovylint_arch::FactPlan::TYPE_REFS));
}

#[test]
fn parses_structure_groups_and_roles() {
    let config = parse(
        r#"
version = 1
[targets]
api = { type = "module", name = "*-api" }
application = { type = "module", name = "*-application" }
domain = { type = "module", name = "*-domain" }
shared = { type = "module", name = "*-shared-models" }
[[structure.group]]
id = "biz"
match = { type = "module", path = "*" }
require = { roles = ["domain"] }
because = "same shape"
[[structure.group.role]]
id = "api"
target = "api"
required = true
max = 1
depends = ["self.application", "peer.shared"]
[[structure.group.role]]
id = "application"
target = "application"
max = 1
depends = []
[[structure.group.role]]
id = "domain"
target = "domain"
required = true
max = 1
depends = ["self.shared"]
[[structure.group.role]]
id = "shared"
target = "shared"
max = 1
depends = []
"#,
    )
    .expect("structure config");
    assert_eq!(config.structures.len(), 1);
    assert_eq!(config.structures[0].id, "biz");
    assert_eq!(config.structures[0].roles.len(), 4);
    assert_eq!(config.structures[0].roles[0].target, "api");
    assert!(matches!(
        config.structures[0].roles[0].depends[0],
        groovylint_arch::RoleRef::Self_(_)
    ));
}

#[test]
fn infers_rule_scope_and_honours_an_override() {
    let config = parse(
        r#"
version = 1
[targets]
m = { type = "module", path = "**" }
d = { type = "module", name = "*-domain" }
c = { type = "class", in = "d" }

[[rule]]
id = "acyclic"
target = "m"
must = { acyclic = true }

[[rule]]
id = "edge"
target = "d"
must = { notDependOn = [] }

[[rule]]
id = "local"
target = "c"
scope = "local"
must = { exist = true }
"#,
    )
    .expect("scope parse");
    assert_eq!(config.rules[0].scope, RuleScope::Global);
    assert_eq!(config.rules[1].scope, RuleScope::Edge);
    assert_eq!(config.rules[2].scope, RuleScope::Local);
    assert_eq!(config.global_rule_count(), 1);
    assert!(!config.needs_full_graph());
}
