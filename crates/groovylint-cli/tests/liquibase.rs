//! Liquibase changelog checks: changed XML is reported, the rest is context.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

struct Project {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Project {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("project");
        let scripts = root.join("mod/src/main/resources/db-scripts");
        fs::create_dir_all(&scripts).expect("dirs");
        fs::write(root.join("mod/build.gradle"), "plugins { id 'groovy' }\n").expect("build");
        fs::write(
            root.join("groovylint.toml"),
            "version = 1\n[liquibase]\n[[liquibase.forbid]]\nelement = \"delete\"\n",
        )
        .expect("config");
        Self { _temp: temp, root }
    }

    fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self
            .root
            .join("mod/src/main/resources/db-scripts")
            .join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("dirs");
        }
        fs::write(&path, text).expect("changelog");
        path
    }

    fn check(&self, resources: &[&Path]) -> std::process::Output {
        let mut command = binary();
        command.args([
            "check",
            "--config",
            self.root.join("groovylint.toml").to_str().expect("config"),
            "--format",
            "json",
        ]);
        for resource in resources {
            command.arg("--resource").arg(resource);
        }
        command.arg(&self.root).output().expect("run check")
    }
}

fn rules(output: &std::process::Output) -> Vec<(String, String)> {
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json output");
    let mut found = Vec::new();
    for file in json["files"].as_array().expect("files") {
        let path = file["path"].as_str().expect("path").to_string();
        for diagnostic in file["diagnostics"].as_array().expect("diagnostics") {
            let rule = diagnostic["rule"].as_str().expect("rule").to_string();
            let message = diagnostic["message"].as_str().expect("message").to_string();
            found.push((path.clone(), format!("{rule}: {message}")));
        }
    }
    found
}

#[test]
fn reports_forbidden_elements_in_selected_changelogs() {
    let project = Project::new();
    let changed = project.script(
        "db-ddl/a.xml",
        "<databaseChangeLog><changeSet id=\"1\"><delete tableName=\"t\"/></changeSet></databaseChangeLog>",
    );

    let output = project.check(&[&changed]);
    let found = rules(&output);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.ends_with("db-ddl/a.xml"), "{found:?}");
    assert!(found[0].1.starts_with("delete:"), "{found:?}");
    assert!(found[0].1.contains("changeSet 1"), "{found:?}");
}

#[test]
fn a_table_spread_over_two_changelogs_is_reported_on_the_selected_one() {
    let project = Project::new();
    let first = project.script(
        "db-ddl/a.xml",
        "<databaseChangeLog><changeSet id=\"1\"><createTable tableName=\"address\"/></changeSet></databaseChangeLog>",
    );
    let second = project.script(
        "db-ddl/b.xml",
        "<databaseChangeLog><changeSet id=\"2\"><addColumn tableName=\"address\"/></changeSet></databaseChangeLog>",
    );

    let output = project.check(&[&second]);
    let found = rules(&output);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.ends_with("db-ddl/b.xml"), "{found:?}");
    assert!(
        found[0].1.starts_with("table-in-multiple-files:"),
        "{found:?}"
    );
    assert!(found[0].1.contains("a.xml"), "{found:?}");

    // A full run (no --resource) reports both sides.
    let output = project.check(&[]);
    let found = rules(&output);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().any(|(path, _)| path.ends_with("a.xml")),
        "{found:?}"
    );
    assert!(first.exists() && second.exists());
}

#[test]
fn selected_files_outside_db_scripts_are_ignored_with_a_warning() {
    let project = Project::new();
    project.script("db-ddl/a.xml", "<databaseChangeLog/>");
    let outside = project.root.join("mod/src/main/resources/messages.xml");
    fs::write(&outside, "<root/>").expect("xml");

    let output = project.check(&[&outside]);
    assert_eq!(rules(&output), Vec::new());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("neither a Liquibase changelog nor a MyBatis mapper"),
        "{stderr}"
    );
}
