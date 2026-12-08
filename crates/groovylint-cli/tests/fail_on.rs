//! `[analysis] fail_on` and `--fail-on`: which findings fail the run.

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

fn run(config: &Path, source: &Path, extra: &[&str]) -> Output {
    let mut command = binary();
    command.args([
        "check",
        "--config",
        config.to_str().expect("config"),
        "--format",
        "json",
    ]);
    command.args(extra);
    command.arg(source);
    command.output().expect("run groovylint")
}

#[test]
fn fail_on_error_ignores_warnings_but_fails_on_errors() {
    let temp = tempfile::tempdir().expect("tempdir");
    let warning_case = temp.path().join("Warning.groovy");
    write(
        &warning_case,
        "import java.util.List\n\n@CompileStatic\nclass Warning {\n}\n",
    );
    let error_case = temp.path().join("Error.groovy");
    write(&error_case, "class Error {\n}\n");

    let warning_config = temp.path().join("warning.toml");
    write(
        &warning_config,
        r#"
version = 1
[analysis]
fail_on = "error"
[rules]
"org.codenarc.rule.imports.UnusedImportRule" = "warning"
"#,
    );
    let output = run(&warning_config, &warning_case, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let count = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["diagnostics"].as_array().expect("diagnostics").len())
        .sum::<usize>();
    assert_eq!(count, 1, "the warning is still reported");

    let error_config = temp.path().join("error.toml");
    write(
        &error_config,
        r#"
version = 1
[analysis]
fail_on = "error"
[rules]
"org.codenarc.rule.convention.CompileStaticRule" = "error"
"#,
    );
    let output = run(&error_config, &error_case, &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn without_fail_on_any_finding_fails_the_run() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("Warning.groovy");
    write(
        &source,
        "import java.util.List\n\n@CompileStatic\nclass Warning {\n}\n",
    );
    let config = temp.path().join("groovylint.toml");
    write(
        &config,
        r#"
version = 1
[rules]
"org.codenarc.rule.imports.UnusedImportRule" = "warning"
"#,
    );
    let output = run(&config, &source, &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn the_flag_overrides_the_configured_threshold() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("Warning.groovy");
    write(
        &source,
        "import java.util.List\n\n@CompileStatic\nclass Warning {\n}\n",
    );
    let config = temp.path().join("groovylint.toml");
    write(
        &config,
        r#"
version = 1
[rules]
"org.codenarc.rule.imports.UnusedImportRule" = "warning"
"#,
    );
    let output = run(&config, &source, &["--fail-on", "error"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn rejected_severity_is_a_usage_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("Warning.groovy");
    write(&source, "class Warning {\n}\n");
    let config = temp.path().join("groovylint.toml");
    write(&config, "version = 1\n");
    let output = run(&config, &source, &["--fail-on", "loud"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn missing_fail_on_value_is_reported_at_parse_time() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("groovylint.toml");
    write(&config, "version = 1\n[analysis]\nfail_on = \"loud\"\n");
    let output = panic_message(&config);
    assert!(output.contains("analysis.fail_on"), "{output}");
}

fn panic_message(config: &Path) -> String {
    let output = binary()
        .args(["check", "--config", config.to_str().expect("config")])
        .arg("/tmp")
        .output()
        .expect("run");
    String::from_utf8_lossy(&output.stderr).to_string()
}
