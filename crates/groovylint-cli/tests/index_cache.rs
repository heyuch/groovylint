//! `groovylint index` reuse: rebuild only when a source changed.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("project");
    fs::create_dir_all(root.join("module/src/main/groovy/com/acme")).expect("dir");
    fs::write(
        root.join("module/build.gradle"),
        "plugins { id 'groovy' }\n",
    )
    .expect("build file");
    let source = root.join("module/src/main/groovy/com/acme/YesOrNo.groovy");
    fs::write(&source, "package com.acme\n\nenum YesOrNo {\n    Y\n}\n").expect("source");
    let output = temp.path().join("index.json");
    (temp, root, output)
}

fn run(root: &std::path::Path, output: &std::path::Path) -> std::process::Output {
    binary()
        .args([
            "index",
            "--project-root",
            root.to_str().expect("root"),
            "--output",
            output.to_str().expect("output"),
        ])
        .arg(root)
        .output()
        .expect("run index")
}

#[test]
fn index_is_reused_until_a_source_changes() {
    let (_temp, root, output) = project();
    let source = root.join("module/src/main/groovy/com/acme/YesOrNo.groovy");

    let first = run(&root, &output);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(stderr.contains("wrote"), "{stderr}");
    assert!(output.is_file());
    assert!(output.with_file_name("index.json.stamp").is_file());

    let second = run(&root, &output);
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("up to date"), "{stderr}");

    std::thread::sleep(std::time::Duration::from_millis(10));
    fs::write(
        &source,
        "package com.acme\n\nenum YesOrNo {\n    Y,\n    N\n}\n",
    )
    .expect("edit");
    let third = run(&root, &output);
    let stderr = String::from_utf8_lossy(&third.stderr);
    assert!(stderr.contains("wrote"), "{stderr}");
}

#[test]
fn a_written_index_is_loaded_by_a_later_check() {
    let (_temp, root, output) = project();
    assert_eq!(run(&root, &output).status.code(), Some(0));

    let source = root.join("module/src/main/groovy/com/acme/Service.groovy");
    fs::write(
        &source,
        "package com.acme\n\nclass Service {\n    void run(String yesOrNo) {\n        if (yesOrNo == 'Y') { }\n    }\n}\n",
    )
    .expect("source");
    let config = root.join("groovylint.toml");
    fs::write(&config, "version = 1\n[rules]\nEnumLiteral = \"warning\"\n").expect("config");

    let output_json = binary()
        .args([
            "check",
            "--config",
            config.to_str().expect("config"),
            "--project-index",
            output.to_str().expect("index"),
            "--format",
            "json",
        ])
        .arg(&root)
        .output()
        .expect("check");
    let stderr = String::from_utf8_lossy(&output_json.stderr);
    assert!(stderr.contains("loaded"), "{stderr}");
    let json: serde_json::Value = serde_json::from_slice(&output_json.stdout).expect("json output");
    let rules: Vec<&str> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .map(|diagnostic| diagnostic["rule"].as_str().expect("rule"))
        .collect();
    assert!(rules.contains(&"EnumLiteral"), "{rules:?}");
}
