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
    assert_eq!(json["summary"]["total"], 2);
    let diagnostics: Vec<_> = json["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["diagnostics"].as_array().expect("diagnostics"))
        .collect();
    let rules: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic["rule"].as_str().expect("rule"))
        .collect();
    assert!(rules.contains(&"structure:biz"));
    assert!(rules.contains(&"api-security"));
    let structure = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["rule"] == "structure:biz")
        .expect("structure finding");
    assert!(
        structure["message"]
            .as_str()
            .is_some_and(|message| message.contains("claim.domain.Claim"))
    );
    assert_eq!(
        structure["help"],
        "api may use its own application/shared and peer shared models"
    );
}
