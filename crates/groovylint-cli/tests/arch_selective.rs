//! Changed-mode architecture: selective universe and global-rule reporting.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, text).expect("write");
}

fn project(root: &Path) {
    write(
        &root.join("module-a/build.gradle"),
        "plugins { id 'groovy' }\n",
    );
    write(
        &root.join("module-b/build.gradle"),
        "plugins { id 'groovy' }\n",
    );
    write(
        &root.join("module-b/src/main/groovy/com/acme/b/B.groovy"),
        "package com.acme.b\n\nclass B {\n}\n",
    );
    write(
        &root.join("module-a/src/main/groovy/com/acme/a/Api.groovy"),
        "package com.acme.a\n\nimport com.acme.b.B\n\nclass Api {\n    B dependency\n}\n",
    );
}

fn analyze(root: &Path, config: &Path, changed: &Path) -> Output {
    binary()
        .args([
            "analyze",
            "--config",
            config.to_str().expect("config"),
            "--changed-files",
            changed.to_str().expect("changed"),
            "--format",
            "json",
        ])
        .arg(root)
        .output()
        .expect("run groovylint")
}

#[test]
fn changed_arch_resolves_referenced_files_and_reports_the_rule() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("project");
    project(&root);
    let config = root.join("groovylint.toml");
    write(
        &config,
        r#"
version = 1

[architecture]
version = 1

[architecture.targets]
b = { type = "package", name = "com.acme.b.**" }

[[architecture.rule]]
id = "a-not-b"
target = { type = "module", name = "*-a" }

[architecture.rule.must]
notDependOn = ["b"]
"#,
    );
    let changed = temp.path().join("changed.txt");
    let api = root.join("module-a/src/main/groovy/com/acme/a/Api.groovy");
    fs::write(&changed, format!("{}\n", api.display())).expect("changed list");

    let output = analyze(&root, &config, &changed);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("selective universe"), "{stderr}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let rules: Vec<&str> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .map(|diagnostic| diagnostic["rule"].as_str().expect("rule"))
        .collect();
    assert!(rules.contains(&"a-not-b"), "{rules:?}");
}

#[test]
fn changed_arch_skips_global_rules_with_a_note() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("project");
    project(&root);
    let config = root.join("groovylint.toml");
    write(
        &config,
        r#"
version = 1

[architecture]
version = 1

[[architecture.rule]]
id = "acyclic"
target = { type = "module", path = "**" }

[architecture.rule.must]
acyclic = true
"#,
    );
    let changed = temp.path().join("changed.txt");
    let api = root.join("module-a/src/main/groovy/com/acme/a/Api.groovy");
    fs::write(&changed, format!("{}\n", api.display())).expect("changed list");

    let output = analyze(&root, &config, &changed);
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("skipped 1 global rule(s)"), "{stderr}");
}

#[test]
fn structure_groups_keep_the_full_universe() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("project");
    project(&root);
    let config = root.join("groovylint.toml");
    write(
        &config,
        r#"
version = 1

[architecture]
version = 1

[architecture.targets]
domain-role = { type = "module", name = "*-domain" }

[[architecture.structure.group]]
id = "biz"
match = { type = "module", path = "module-*" }
require = { roles = ["domain"] }

[[architecture.structure.group.role]]
id = "domain"
target = "domain-role"
required = false
"#,
    );
    let changed = temp.path().join("changed.txt");
    let api = root.join("module-a/src/main/groovy/com/acme/a/Api.groovy");
    fs::write(&changed, format!("{}\n", api.display())).expect("changed list");

    let output = analyze(&root, &config, &changed);
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("selective universe"), "{stderr}");
}
