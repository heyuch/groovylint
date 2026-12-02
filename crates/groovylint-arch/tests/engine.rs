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
