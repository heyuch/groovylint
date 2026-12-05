use std::fs;
use std::path::Path;

use groovylint_arch::{Project, collect};
use groovylint_core::SourceFile;
use groovylint_syntax::parser::parse;

fn module(root: &Path, relative: &str, module: &str, body: &str) -> groovylint_arch::FileFacts {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).expect("dirs");
    fs::write(&path, body).expect("source");
    fs::write(path.parent().unwrap().join("build.gradle"), "").expect("build file");
    let source = SourceFile::new(path.clone(), body);
    let parsed = parse(source.text()).expect("parse");
    collect(&path, module, &parsed.script)
}

#[test]
fn duplicate_fqns_are_kept_as_distinct_class_ids() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    fs::write(root.join("build.gradle"), "").expect("root build");
    let a = module(
        root,
        "a/src/main/groovy/com/acme/Foo.groovy",
        "a",
        "package com.acme\nclass Foo {}\n",
    );
    let b = module(
        root,
        "b/src/main/groovy/com/acme/Foo.groovy",
        "b",
        "package com.acme\nclass Foo {}\n",
    );
    let project = Project::new(root, vec![a, b]);
    assert_eq!(project.class_ids.len(), 2);
    assert!(
        project.classes.is_empty(),
        "ambiguous FQN must not be in the unique view"
    );
    assert!(project.ambiguous_classes.contains("com.acme.Foo"));
    let ids: Vec<_> = project.class_ids.keys().cloned().collect();
    assert_eq!(
        project
            .class_by_id(&ids[0])
            .map(|class| class.module.as_str()),
        Some("a")
    );
    assert_eq!(
        project
            .class_by_id(&ids[1])
            .map(|class| class.module.as_str()),
        Some("b")
    );
}

#[test]
fn raw_file_facts_are_not_mutated_by_project_resolution() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    fs::write(root.join("build.gradle"), "").expect("root build");
    let facts = module(
        root,
        "a/src/main/groovy/com/acme/Foo.groovy",
        "a",
        "package com.acme\n@Deprecated\nclass Foo {}\n",
    );
    let project = Project::new(root, vec![facts.clone()]);
    let raw = &project.files.values().next().expect("file").classes[0].annotations[0];
    assert_eq!(raw.qualified, None);
    let resolved = &project.class("com.acme.Foo").expect("class").annotations[0];
    assert!(resolved.qualified.is_some());
}

#[test]
fn project_can_be_built_from_all_symbols_and_changed_references() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    fs::write(root.join("build.gradle"), "").expect("root build");
    let target = module(
        root,
        "claim/claim-domain/src/main/groovy/com/acme/claim/domain/Claim.groovy",
        "claim:claim-domain",
        "package com.acme.claim.domain\nclass Claim {}\n",
    );
    let source = module(
        root,
        "policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy",
        "policy:policy-api",
        "package com.acme.policy.api\nimport com.acme.claim.domain.Claim\nclass PolicyApi { Claim claim }\n",
    );
    let symbols = vec![target.symbols(), source.symbols()];
    let references = vec![source.reference_facts()];
    let project = Project::from_parts(root, symbols, references);
    assert_eq!(project.class_ids.len(), 2);
    assert_eq!(project.edges.len(), 1);
    let edge = &project.edges[0];
    assert_eq!(edge.from, "com.acme.policy.api.PolicyApi");
    assert_eq!(edge.to, "com.acme.claim.domain.Claim");
    assert_eq!(
        project.class_module("com.acme.claim.domain.Claim"),
        Some("claim:claim-domain")
    );
}

#[test]
fn ambiguous_classes_are_distinct_architecture_nodes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    fs::write(root.join("build.gradle"), "").expect("root build");
    let a = module(
        root,
        "a/src/main/groovy/com/acme/Foo.groovy",
        "a",
        "package com.acme\nclass Foo {}\n",
    );
    let b = module(
        root,
        "b/src/main/groovy/com/acme/Foo.groovy",
        "b",
        "package com.acme\nclass Foo {}\n",
    );
    let project = Project::new(root, vec![a, b]);
    let config = groovylint_arch::parse(
        r#"
version = 1
[targets.foo]
type = "class"
name = "Foo"
[[rule]]
id = "foo-must-be-deprecated"
target = "foo"
[rule.must]
annotatedWith = ["Deprecated"]
"#,
    )
    .expect("config");
    let findings = groovylint_arch::check(&config, &project);
    assert_eq!(findings.len(), 2, "{findings:?}");
    let paths: std::collections::BTreeSet<_> =
        findings.iter().map(|finding| &finding.path).collect();
    assert_eq!(paths.len(), 2);
}
