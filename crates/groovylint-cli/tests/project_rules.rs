//! End-to-end tests for the unified configuration and the project-wide rules.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/project-rules")
        .canonicalize()
        .expect("fixture path")
}

fn arch_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/arch-monorepo")
        .canonicalize()
        .expect("arch fixture path")
}

fn run(args: &[&str]) -> Output {
    binary().args(args).output().expect("run groovylint")
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).expect("valid JSON output")
}

/// `(rule, path)` for every finding.
fn findings(value: &serde_json::Value) -> Vec<(String, String)> {
    value["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| {
            let path = file["path"].as_str().unwrap_or_default().to_string();
            file["diagnostics"]
                .as_array()
                .expect("diagnostics")
                .iter()
                .map(move |diagnostic| {
                    (
                        diagnostic["rule"].as_str().unwrap_or_default().to_string(),
                        path.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("target dir");
    for entry in fs::read_dir(source).expect("read source") {
        let entry = entry.expect("entry");
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &destination);
        } else {
            fs::copy(&path, &destination).expect("copy");
        }
    }
}

#[test]
fn check_runs_project_rules_from_unified_config() {
    let root = fixture();
    let output = run(&[
        "check",
        "--config",
        root.join("groovylint.toml").to_str().expect("config"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("project index:"), "{stderr}");

    let findings = findings(&json(&output));
    let rules: Vec<&str> = findings.iter().map(|(rule, _)| rule.as_str()).collect();
    assert!(rules.contains(&"EnumLiteral"), "{rules:?}");
    assert!(rules.contains(&"I18nText"), "{rules:?}");
    assert_eq!(findings.len(), 2, "{findings:?}");
}

#[test]
fn unified_config_drives_analyze() {
    let root = fixture();
    let output = run(&[
        "analyze",
        "--config",
        root.join("groovylint.toml").to_str().expect("config"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(findings(&json(&output)).len(), 2);
}

#[test]
fn strict_mode_config_reports_text_of_unknown_origin() {
    let root = fixture();
    let output = run(&[
        "check",
        "--config",
        root.join("strict.toml").to_str().expect("config"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let json = json(&output);
    let findings = findings(&json);
    assert_eq!(findings.len(), 3, "{findings:?}");
    let messages: Vec<&str> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .map(|diagnostic| diagnostic["message"].as_str().unwrap_or_default())
        .collect();
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unknown origin")),
        "{messages:?}"
    );
}

#[test]
fn changed_files_still_use_the_full_project_index() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("project-rules");
    copy_tree(&fixture(), &root);
    let changed_list = temp.path().join("changed.txt");
    let consumer =
        root.join("claim/claim-domain/src/main/groovy/com/acme/claim/domain/OrderService.groovy");
    fs::write(&changed_list, format!("{}\n", consumer.display())).expect("changed list");

    let output = run(&[
        "check",
        "--config",
        root.join("groovylint.toml").to_str().expect("config"),
        "--changed-files",
        changed_list.to_str().expect("changed list"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let findings = findings(&json(&output));
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(
        findings
            .iter()
            .all(|(_, path)| path.contains("OrderService")),
        "{findings:?}"
    );
}

#[test]
fn check_rejects_an_architecture_configuration() {
    let root = arch_fixture();
    let output = run(&[
        "check",
        "--config",
        root.join("architecture.toml").to_str().expect("config"),
        root.to_str().expect("root"),
    ]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not a ruleset"), "{stderr}");
}

#[test]
fn arch_accepts_a_unified_config() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("groovylint.toml");
    fs::write(
        &config,
        r#"
version = 1

[architecture]
version = 1

[[architecture.rule]]
id = "module-acyclic"
target = { type = "module", path = "**" }

[architecture.rule.must]
acyclic = true
"#,
    )
    .expect("config");
    let root = arch_fixture();
    let output = run(&[
        "arch",
        "--config",
        config.to_str().expect("config"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("error"), "{stderr}");

    // `analyze` reads the same embedded section, so one file drives both analyzers.
    let analyze = run(&[
        "analyze",
        "--config",
        config.to_str().expect("config"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    assert!(matches!(analyze.status.code(), Some(0 | 1)), "{analyze:?}");
    assert_eq!(
        findings(&json(&analyze)).len(),
        findings(&json(&output)).len()
    );
}

#[test]
fn xml_rulesets_are_still_imported() {
    let root = fixture();
    let output = run(&[
        "check",
        "--config",
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/strict.xml")
            .to_str()
            .expect("ruleset"),
        "--format",
        "json",
        root.to_str().expect("root"),
    ]);
    // The ruleset enables CodeNarc rules only; the project rules stay off.
    let findings = findings(&json(&output));
    assert!(
        findings.iter().all(|(rule, _)| rule != "EnumLiteral"),
        "{findings:?}"
    );
}
