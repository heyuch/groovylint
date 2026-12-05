use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/arch-monorepo")
        .canonicalize()
        .expect("fixture path")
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

fn count_findings(value: &serde_json::Value) -> usize {
    value["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .count()
}

#[test]
fn analyze_arch_matches_the_arch_command() {
    let root = fixture();
    let arch = binary()
        .args([
            "arch",
            "--config",
            root.join("architecture.toml").to_str().expect("config"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("arch");
    let analyze = binary()
        .args([
            "analyze",
            "--arch-config",
            root.join("architecture.toml").to_str().expect("config"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("analyze");
    assert_eq!(analyze.status.code(), arch.status.code());
    let arch_json: serde_json::Value = serde_json::from_slice(&arch.stdout).expect("arch json");
    let analyze_json: serde_json::Value =
        serde_json::from_slice(&analyze.stdout).expect("analyze json");
    assert_eq!(count_findings(&arch_json), count_findings(&analyze_json));
}

#[test]
fn analyze_runs_rules_and_arch_over_the_same_file_set() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("monorepo");
    copy_tree(&fixture(), &root);
    fs::write(
        root.join("policy/policy-api/src/main/groovy/com/acme/policy/api/Extra.groovy"),
        "package com.acme.policy.api\n\nclass Extra {\n    void run() {\n        if (ready) {\n        }\n    }\n}\n",
    )
    .expect("extra");
    let rules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/strict.xml");
    let output = binary()
        .args([
            "analyze",
            "--rules",
            rules.to_str().expect("rules"),
            "--arch-config",
            root.join("architecture.toml").to_str().expect("config"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("analyze");
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let rules: Vec<_> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .map(|diagnostic| diagnostic["rule"].as_str().expect("rule"))
        .collect();
    assert!(rules.contains(&"EmptyIfStatement"), "{rules:?}");
    assert!(
        rules.iter().any(|rule| rule.starts_with("structure:")),
        "{rules:?}"
    );
}

#[test]
fn analyze_arch_with_baseline_accepts_existing_findings() {
    let temp = tempfile::tempdir().expect("tempdir");
    let baseline = temp.path().join("baseline.jsonl");
    let root = fixture();
    let config = root.join("architecture.toml");
    let init = binary()
        .args([
            "baseline",
            "init",
            "--file",
            baseline.to_str().expect("baseline"),
            "--arch-config",
            config.to_str().expect("config"),
        ])
        .arg(&root)
        .output()
        .expect("init");
    assert!(init.status.success(), "{init:?}");

    let output = binary()
        .args([
            "analyze",
            "--arch-config",
            config.to_str().expect("config"),
            "--baseline",
            baseline.to_str().expect("baseline"),
        ])
        .arg(&root)
        .output()
        .expect("analyze");
    assert!(output.status.success(), "{output:?}");

    let shown = binary()
        .args([
            "analyze",
            "--arch-config",
            config.to_str().expect("config"),
            "--baseline",
            baseline.to_str().expect("baseline"),
            "--show-baselined",
        ])
        .arg(&root)
        .output()
        .expect("shown");
    assert!(shown.status.success(), "{shown:?}");
}

#[test]
fn changed_files_architecture_uses_full_symbols_but_reports_only_changed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let changed_list = temp.path().join("changed.txt");
    let root = fixture();
    let policy_api =
        root.join("policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy");
    fs::write(&changed_list, format!("{}\n", policy_api.display())).expect("changed list");
    let config = root.join("architecture.toml");

    let full = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("full arch");
    let changed = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--changed-files",
            changed_list.to_str().expect("changed list"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("changed arch");
    assert_eq!(changed.status.code(), Some(1));
    let full_json: serde_json::Value = serde_json::from_slice(&full.stdout).expect("full json");
    let changed_json: serde_json::Value =
        serde_json::from_slice(&changed.stdout).expect("changed json");
    let full_rule = full_json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .find(|diagnostic| {
            diagnostic["rule"] == "structure:biz"
                && diagnostic["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("PolicyApi"))
        })
        .expect("full PolicyApi finding");
    let changed_rule = changed_json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .find(|diagnostic| diagnostic["rule"] == "structure:biz")
        .expect("changed PolicyApi finding");
    assert_eq!(full_rule["message"], changed_rule["message"]);
}

#[test]
fn changed_files_baseline_does_not_mark_unchanged_entries_stale() {
    let temp = tempfile::tempdir().expect("tempdir");
    let baseline = temp.path().join("baseline.jsonl");
    let changed_list = temp.path().join("changed.txt");
    let root = fixture();
    let config = root.join("architecture.toml");
    let policy_api =
        root.join("policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy");
    fs::write(&changed_list, format!("{}\n", policy_api.display())).expect("changed list");
    let init = binary()
        .args([
            "baseline",
            "init",
            "--file",
            baseline.to_str().expect("baseline"),
            "--arch-config",
            config.to_str().expect("config"),
        ])
        .arg(&root)
        .output()
        .expect("init");
    assert!(init.status.success(), "{init:?}");
    let check = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--changed-files",
            changed_list.to_str().expect("changed list"),
            "--baseline",
            baseline.to_str().expect("baseline"),
        ])
        .arg(&root)
        .output()
        .expect("changed baseline");
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn symbol_cache_is_written_and_reused_for_changed_architecture() {
    let temp = tempfile::tempdir().expect("tempdir");
    let cache = temp.path().join("cache");
    let changed_list = temp.path().join("changed.txt");
    let root = fixture();
    let config = root.join("architecture.toml");
    let policy_api =
        root.join("policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy");
    fs::write(&changed_list, format!("{}\n", policy_api.display())).expect("changed list");

    let full = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--cache-dir",
            cache.to_str().expect("cache"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("full");
    assert!(
        full.status.success() || full.status.code() == Some(1),
        "{full:?}"
    );
    assert!(cache.join("symbols-v1.json").exists(), "cache file missing");

    let changed = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--cache-dir",
            cache.to_str().expect("cache"),
            "--changed-files",
            changed_list.to_str().expect("changed"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("changed");
    assert_eq!(changed.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&changed.stdout).expect("json");
    assert!(count_findings(&json) > 0);
}

#[test]
fn changed_run_with_cache_does_not_parse_unchanged_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("monorepo");
    copy_tree(&fixture(), &root);
    let cache = temp.path().join("cache");
    let config = root.join("architecture.toml");
    let full = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--cache-dir",
            cache.to_str().expect("cache"),
        ])
        .arg(&root)
        .output()
        .expect("full");
    assert!(
        full.status.success() || full.status.code() == Some(1),
        "{full:?}"
    );

    // An invalid unchanged file must not be parsed by the changed run.
    fs::write(
        root.join("claim/claim-domain/src/main/groovy/com/acme/claim/domain/Claim.groovy"),
        "this is not valid groovy {{{\n",
    )
    .expect("break unchanged");
    let changed_list = temp.path().join("changed.txt");
    let policy_api =
        root.join("policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy");
    fs::write(&changed_list, format!("{}\n", policy_api.display())).expect("changed");
    let changed = binary()
        .args([
            "arch",
            "--config",
            config.to_str().expect("config"),
            "--cache-dir",
            cache.to_str().expect("cache"),
            "--changed-files",
            changed_list.to_str().expect("changed"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("changed");
    assert_eq!(changed.status.code(), Some(1), "{changed:?}");
    let json: serde_json::Value = serde_json::from_slice(&changed.stdout).expect("json");
    let diagnostics: Vec<_> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .collect();
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic["rule"] != "ParseError"),
        "{diagnostics:?}"
    );
}
