use std::fs;
use std::path::Path;

use groovylint_arch::{Project, check, collect, module_for, parse as parse_config};
use groovylint_core::SourceFile;
use groovylint_syntax::parser::parse;

fn project(root: &Path, sources: &[(&str, &str)]) -> Project {
    let mut files = Vec::new();
    for (relative, text) in sources {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create source dir");
        }
        fs::write(&path, text).expect("write source");
        let source = SourceFile::new(path.clone(), *text);
        let parsed = parse(source.text()).expect("source parses");
        let module = module_for(&path, root);
        files.push(collect(&path, &module, &parsed.script));
    }
    Project::new(root, files)
}

#[test]
fn detects_forbidden_class_dependency() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("acme-billing-domain/build.gradle", ""),
        (
            "acme-billing-domain/src/main/groovy/com/acme/domain/OrderService.groovy",
            "package com.acme.domain\nclass OrderService {}\n",
        ),
        ("acme-billing-adapter/build.gradle", ""),
        (
            "acme-billing-adapter/src/main/groovy/com/acme/adapter/OrderController.groovy",
            "package com.acme.adapter\nimport com.acme.domain.OrderService\nclass OrderController {\n  OrderService service\n}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1
[targets]
domain-module = { type = "module", name = "*-domain" }
adapter-module = { type = "module", name = "*-adapter" }
domain-class = { type = "class", in = "domain-module" }
adapter-class = { type = "class", in = "adapter-module" }
[[rule]]
id = "adapter-must-not-reach-domain"
target = "adapter-class"
because = "adapter calls application, not domain"
[rule.must]
notDependOn = ["domain-class"]
"#,
    )
    .expect("config parses");
    let findings = check(&config, &project);
    assert!(
        findings
            .iter()
            .any(|finding| finding.rule == "adapter-must-not-reach-domain"),
        "{findings:?}"
    );
}

#[test]
fn checks_annotations_and_counts() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("app-domain/build.gradle", ""),
        ("app-adapter/build.gradle", ""),
        (
            "app-domain/src/main/groovy/com/acme/domain/OrderService.groovy",
            "package com.acme.domain\n@Service\nclass OrderService {\n  private String name\n  void run() {}\n}\n",
        ),
        (
            "app-adapter/src/main/groovy/com/acme/adapter/Controller.groovy",
            "package com.acme.adapter\nclass Controller {}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1
[targets]
domain-module = { type = "module", name = "*-domain" }
domain-class = { type = "class", in = "domain-module" }
service = { type = "class", in = "domain-module", name = "*Service" }
[[rule]]
id = "services-are-components"
target = "service"
[rule.must]
annotatedWith = ["Service"]
[rule.must.allFields]
modifiers = ["private"]
[[rule]]
id = "domain-shape"
target = "domain-module"
[rule.must]
children = ["domain-module"]
[rule.must.counts]
"domain-module" = ">=1"
"#,
    )
    .expect("config parses");
    let findings = check(&config, &project);
    assert!(
        findings
            .iter()
            .all(|finding| finding.rule != "services-are-components"),
        "service annotation and private field should pass: {findings:?}"
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.rule == "domain-shape"),
        "domain module has no domain child: {findings:?}"
    );
}

#[test]
fn return_type_constraints_see_generic_arguments() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("acme-billing-domain/build.gradle", ""),
        (
            "acme-billing-domain/src/main/groovy/com/acme/domain/FileRepository.groovy",
            "package com.acme.domain\n\
             class OutputFileDO {}\n\
             class FileRepository {\n\
             \x20 List<OutputFileDO> query() { return null }\n\
             \x20 String name() { return 'files' }\n\
             }\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1
[targets]
do-class = { type = "class", name = "*DO" }
repository = { type = "class", name = "*Repository" }
repository-method = { type = "method", in = "repository" }
[[rule]]
id = "repository-must-not-return-do"
target = "repository-method"
because = "a repository returns page or model, never a DO"
[rule.must]
notRawReturnType = ["do-class"]
"#,
    )
    .expect("config parses");
    let findings = check(&config, &project);

    let reported: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.rule == "repository-must-not-return-do")
        .map(|finding| finding.message.as_str())
        .collect();
    assert_eq!(
        reported.len(),
        1,
        "only the generic return type is a violation: {findings:?}"
    );
}

#[test]
fn constant_returns_resolve_qualified_bare_and_imported_names() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let source = "package com.acme\n\
         class MasterTableConst {\n\
         \x20 static final String ORDER = 'order'\n\
         }\n\
         interface BaseEnum { String getMTName() }\n\
         class Qualified implements BaseEnum {\n\
         \x20 String getMTName() { return MasterTableConst.ORDER }\n\
         }\n\
         class Imported implements BaseEnum {\n\
         \x20 String getMTName() { return NOPE }\n\
         }\n\
         class Literal implements BaseEnum {\n\
         \x20 String getMTName() { return 'order' }\n\
         }\n\
         class Maybe implements BaseEnum {\n\
         \x20 String getMTName() { return null }\n\
         }\n";
    let sources = [(
        "acme-billing-domain/src/main/groovy/com/acme/E.groovy",
        source,
    )];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1
[targets]
master-table-const = { type = "class", name = "*MasterTableConst" }
enum-base = { type = "class", implements = ["BaseEnum"] }
[[rule]]
id = "mt-name-from-const"
target = "enum-base"
because = "the master table name comes from a constant, or is absent"
[rule.must]
allMethods = { match = { name = "getMTName" }, must = { returnsConstantOf = { from = ["master-table-const"], orNull = true } } }
"#,
    )
    .expect("config parses");
    let findings = check(&config, &project);
    let reported: Vec<String> = findings
        .iter()
        .filter(|finding| finding.rule == "mt-name-from-const")
        .map(|finding| finding.message.clone())
        .collect();
    assert_eq!(
        reported.len(),
        2,
        "only the unresolved name and the literal are violations: {findings:?}"
    );
}

#[test]
fn module_rules_ignore_references_inside_the_same_module() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("a-domain/build.gradle", ""),
        (
            "a-domain/src/main/groovy/com/x/a/One.groovy",
            "package com.x.a\nclass One { Two two; com.x.b.Three three }\n",
        ),
        (
            "a-domain/src/main/groovy/com/x/a/Two.groovy",
            "package com.x.a\nclass Two {}\n",
        ),
        ("b-domain/build.gradle", ""),
        (
            "b-domain/src/main/groovy/com/x/b/Three.groovy",
            "package com.x.b\nclass Three {}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
domain = { type = "module", name = "*-domain" }

[[rule]]
id = "domain-only-client"
target = "domain"
because = "domain modules may only depend on clients"

[rule.must]
notDependOn = ["domain"]
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    let targets: Vec<&str> = findings
        .iter()
        .map(|finding| finding.message.as_str())
        .collect();
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert!(targets[0].contains("Three"), "{targets:?}");
}

#[test]
fn module_depend_only_on_ignores_self_and_library_references() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("a-domain/build.gradle", ""),
        (
            "a-domain/src/main/groovy/com/x/a/One.groovy",
            "package com.x.a\nimport org.springframework.beans.factory.annotation.Autowired\nclass One { Two two; com.x.b.Three three; @Autowired Object bean }\n",
        ),
        (
            "a-domain/src/main/groovy/com/x/a/Two.groovy",
            "package com.x.a\nclass Two {}\n",
        ),
        ("b-domain/build.gradle", ""),
        (
            "b-domain/src/main/groovy/com/x/b/Three.groovy",
            "package com.x.b\nclass Three {}\n",
        ),
        ("c-client/build.gradle", ""),
        (
            "c-client/src/main/groovy/com/x/c/Client.groovy",
            "package com.x.c\nclass Client {}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
domain = { type = "module", name = "*-domain" }
client = { type = "module", name = "*-client" }

[[rule]]
id = "domain-only-client"
target = "domain"
because = "domain modules may only depend on clients"

[rule.must]
dependOnlyOn = ["client"]
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].message.contains("com.x.b.Three"),
        "{findings:?}"
    );
}

#[test]
fn field_type_and_constant_return_contracts() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("customer-infra/build.gradle", ""),
        (
            "customer-infra/src/main/groovy/com/x/po/CustomerAssetPO.groovy",
            "package com.x.po\n\
             class CustomerAssetPO {\n\
                 static final String TABLE_NAME = 'customer_asset'\n\
                 String status\n\
                 String getDatabaseTableName() { return TABLE_NAME }\n\
                 String literalName() { return 'literal' }\n\
             }\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
po = { type = "class", name = "*PO" }
table-name = { type = "method", in = "po", name = "getDatabaseTableName" }

[[rule]]
id = "po-status-enum"
target = "po"
because = "status must be an enum"

[rule.must]
fieldType = [{ name = "status", type = ["ActiveOrInactiveEnum"] }]

[[rule]]
id = "table-name-constant"
target = "table-name"
because = "return a constant"

[rule.must]
returnsConstantOf = { from = ["any"] }
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, "po-status-enum");
    assert!(findings[0].message.contains("status"));
    assert!(findings[0].message.contains("ActiveOrInactiveEnum"));
}

#[test]
fn mt_name_contract_allows_null_and_master_table_constants() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("mods/build.gradle", ""),
        (
            "mods/src/main/groovy/com/x/MasterTableConst.groovy",
            "package com.x\nclass MasterTableConst { static final String A = 'a' }\n",
        ),
        (
            "mods/src/main/groovy/com/x/Good.groovy",
            "package com.x\nenum Good implements BaseEnum { String getMTName() { return MasterTableConst.A } }\n",
        ),
        (
            "mods/src/main/groovy/com/x/NullOk.groovy",
            "package com.x\nenum NullOk implements BaseEnum { String getMTName() { return null } }\n",
        ),
        (
            "mods/src/main/groovy/com/x/Bad.groovy",
            "package com.x\nenum Bad implements BaseEnum { static final String B = 'b'; String getMTName() { return B } }\n",
        ),
        (
            "mods/src/main/groovy/com/x/Literal.groovy",
            "package com.x\nenum Literal implements BaseEnum { String getMTName() { return 'x' } }\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
base-enum = { type = "class", implements = ["BaseEnum"] }
master = { type = "class", name = "MasterTableConst" }
mt-name = { type = "method", in = "base-enum", name = "getMTName" }

[[rule]]
id = "mt-name"
target = "mt-name"
because = "only MasterTableConst constants or null"

[rule.must]
returnsConstantOf = { from = ["master"], orNull = true }
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(
        findings
            .iter()
            .any(|finding| finding.path.ends_with("Bad.groovy")),
        "{findings:?}"
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.path.ends_with("Literal.groovy")),
        "{findings:?}"
    );
}

#[test]
fn class_targets_match_fully_qualified_names() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("mod/build.gradle", ""),
        (
            "mod/src/main/groovy/com/x/Foo.groovy",
            "package com.x\nclass Foo {}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
foo = { type = "class", name = "com.x.Foo" }

[[rule]]
id = "no-foo"
target = "foo"
because = "no Foo"

[rule.must]
exist = false
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, "no-foo");
}

#[test]
fn not_delegates_to_detects_the_four_forwarding_shapes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("mod/build.gradle", ""),
        (
            "mod/src/main/groovy/com/x/CustomerScheduleRepository.groovy",
            "package com.x\ninterface CustomerScheduleRepository { String loadSchedule(String id) }\n",
        ),
        (
            "mod/src/main/groovy/com/x/OtherClient.groovy",
            "package com.x\ninterface OtherClient { String loadOther(String id) }\n",
        ),
        (
            "mod/src/main/groovy/com/x/CustomerAssetConfigurationService.groovy",
            "package com.x\n\
             class CustomerAssetConfigurationService {\n\
                 CustomerScheduleRepository repository\n\
                 OtherClient otherClient\n\
                 String loadConfiguration(String id) {\n\
                     SysParamAssert.notEmpty(id, 'id')\n\
                     return repository.loadSchedule(id)\n\
                 }\n\
                 String loadWithLocal(String id) {\n\
                     String value = repository.loadSchedule(id)\n\
                     return value\n\
                 }\n\
                 String loadWithAssign(String id) {\n\
                     String value\n\
                     value = repository.loadSchedule(id)\n\
                     return value\n\
                 }\n\
                 void refresh(String id) {\n\
                     repository.loadSchedule(id)\n\
                 }\n\
                 String withLogic(String id) {\n\
                     String value = repository.loadSchedule(id)\n\
                     return value.trim()\n\
                 }\n\
                 String fromOther(String id) {\n\
                     return otherClient.loadOther(id)\n\
                 }\n\
             }\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
service = { type = "class", name = "*Service" }
service-method = { type = "method", in = "service" }
repository = { type = "class", name = "*Repository" }

[[rule]]
id = "no-delegation"
target = "service-method"
because = "call the repository directly"

[rule.must]
notDelegatesTo = { targets = ["repository"], guards = ["SysParamAssert"], prefixes = ["load"], allowVoid = true }
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    let mut messages: Vec<String> = findings
        .into_iter()
        .map(|finding| finding.message)
        .collect();
    messages.sort();
    assert_eq!(messages.len(), 4, "{messages:?}");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("loadConfiguration"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("loadWithLocal"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("loadWithAssign"))
    );
    assert!(messages.iter().any(|message| message.contains("refresh")));
}

#[test]
fn not_returns_null_reports_only_the_selected_methods() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let sources = [
        ("mod/build.gradle", ""),
        (
            "mod/src/main/groovy/com/x/OrderRepositoryImpl.groovy",
            "package com.x\n\
             class OrderRepositoryImpl {\n\
                 String loadOrder() {\n\
                     return null\n\
                 }\n\
                 String loadValid() {\n\
                     return 'order'\n\
                 }\n\
                 String findOrder() {\n\
                     return null\n\
                 }\n\
             }\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(
        r#"
version = 1

[targets]
load-method = { type = "method", name = "load*" }

[[rule]]
id = "load-must-not-return-null"
target = "load-method"
because = "load methods must not return null"

[rule.must]
notReturnsNull = true
"#,
    )
    .expect("config");
    let findings = check(&config, &project);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].message.contains("loadOrder"), "{findings:?}");
}
