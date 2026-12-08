//! `MyBatis` mapper XML checks: forbidden statements and SQL literals.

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
        fs::create_dir_all(root.join("mod/src/main/resources/mapper")).expect("dirs");
        fs::write(root.join("mod/build.gradle"), "plugins { id 'groovy' }\n").expect("build");
        fs::write(
            root.join("groovylint.toml"),
            "version = 1\n[mybatis]\nforbid = [\"delete\"]\nsql_literals = true\nallow_literals = [\"%x%\"]\n",
        )
        .expect("config");
        Self { _temp: temp, root }
    }

    fn mapper(&self, name: &str, body: &str) -> PathBuf {
        let path = self.root.join("mod/src/main/resources/mapper").join(name);
        fs::write(&path, body).expect("mapper");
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

fn found(output: &std::process::Output) -> Vec<(String, String)> {
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let mut findings = Vec::new();
    for file in json["files"].as_array().expect("files") {
        let path = file["path"].as_str().expect("path").to_string();
        for diagnostic in file["diagnostics"].as_array().expect("diagnostics") {
            findings.push((
                path.clone(),
                diagnostic["rule"].as_str().expect("rule").to_string(),
            ));
        }
    }
    findings
}

#[test]
fn reports_delete_statements_and_unlisted_literals() {
    let project = Project::new();
    let mapper = project.mapper(
        "CustomerAssetPOMapper.xml",
        "<mapper><delete id=\"d\">delete from customer_asset</delete><select id=\"s\">select * from customer_asset where status = 'INACTIVE' and name like '%x%'</select></mapper>",
    );

    let output = project.check(&[&mapper]);
    let findings = found(&output);
    let rules: Vec<&str> = findings.iter().map(|(_, rule)| rule.as_str()).collect();
    assert_eq!(rules, vec!["mybatis.delete", "sql-literal"], "{findings:?}");
}

#[test]
fn only_the_selected_mapper_is_reported() {
    let project = Project::new();
    project.mapper(
        "OtherMapper.xml",
        "<mapper><delete id=\"d\">delete from other</delete></mapper>",
    );
    let selected = project.mapper(
        "SelectedMapper.xml",
        "<mapper><select id=\"s\">select * from t where a = 'b'</select></mapper>",
    );

    let output = project.check(&[&selected]);
    let findings = found(&output);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].0.ends_with("SelectedMapper.xml"),
        "{findings:?}"
    );
    assert_eq!(findings[0].1, "sql-literal");
}
