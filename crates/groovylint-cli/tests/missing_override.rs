//! `MissingOverrideAnnotation` resolves supertypes declared in other files.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

struct Project {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Project {
    fn new(annotated: bool) -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("project");
        let source = root.join("mod/src/main/groovy/com/acme");
        fs::create_dir_all(source.join("client")).expect("dirs");
        fs::create_dir_all(source.join("impl")).expect("dirs");
        fs::write(root.join("mod/build.gradle"), "plugins { id 'groovy' }\n").expect("build");
        fs::write(
            root.join("groovylint.toml"),
            "version = 1\n[rules]\nMissingOverrideAnnotation = \"warning\"\n",
        )
        .expect("config");
        fs::write(
            source.join("client/Client.groovy"),
            "package com.acme.client\n\ninterface Client {\n    String name()\n}\n",
        )
        .expect("interface");
        let annotation = if annotated { "@Override\n    " } else { "" };
        fs::write(
            source.join("impl/ClientImpl.groovy"),
            format!(
                "package com.acme.impl\n\nimport com.acme.client.Client\n\nclass ClientImpl implements Client {{\n    {annotation}String name() {{\n        return 'x'\n    }}\n}}\n"
            ),
        )
        .expect("implementation");
        Self { _temp: temp, root }
    }

    fn check(&self) -> std::process::Output {
        binary()
            .args([
                "check",
                "--config",
                self.root.join("groovylint.toml").to_str().expect("config"),
                "--format",
                "json",
            ])
            .arg(&self.root)
            .output()
            .expect("run check")
    }
}

fn rules(output: &std::process::Output) -> Vec<String> {
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json output");
    let mut found = Vec::new();
    for file in json["files"].as_array().expect("files") {
        for diagnostic in file["diagnostics"].as_array().expect("diagnostics") {
            found.push(diagnostic["rule"].as_str().expect("rule").to_string());
        }
    }
    found
}

fn run(project: &Project) -> Vec<String> {
    rules(&project.check())
}

#[test]
fn reports_an_override_of_an_interface_in_another_file() {
    let project = Project::new(false);
    let found = run(&project);
    assert_eq!(found, vec!["MissingOverrideAnnotation".to_string()]);
}

#[test]
fn an_annotated_override_is_clean() {
    let project = Project::new(true);
    let found = run(&project);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn the_finding_points_at_the_method() {
    let project = Project::new(false);
    let output = project.check();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json output");
    let file = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .find(|file| {
            file["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("ClientImpl.groovy"))
        })
        .expect("ClientImpl report");
    let line = file["diagnostics"][0]["start"]["line"]
        .as_u64()
        .expect("line");
    assert_eq!(line, 6, "the method declaration line");
}
