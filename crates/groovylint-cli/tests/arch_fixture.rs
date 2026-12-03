use std::path::PathBuf;
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

#[test]
fn real_groovy_monorepo_reports_only_cross_business_domain_dependency() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/arch-monorepo")
        .canonicalize()
        .expect("fixture path");
    let output = binary()
        .arg("arch")
        .arg("--config")
        .arg(fixture.join("architecture.toml"))
        .arg("--format")
        .arg("json")
        .arg(&fixture)
        .output()
        .expect("run arch");
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid JSON output");
    assert_eq!(json["summary"]["total"], 1);
    assert_eq!(json["files"][0]["diagnostics"][0]["rule"], "structure:biz");
    assert!(
        json["files"][0]["diagnostics"][0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("claim.domain.Claim"))
    );
    assert_eq!(
        json["files"][0]["diagnostics"][0]["help"],
        "api may use its own application/shared and peer shared models"
    );
}
