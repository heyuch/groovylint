use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_groovylint"))
}

fn strict_ruleset() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/strict.xml")
}

#[test]
fn baseline_accepts_existing_findings_and_rejects_new_ones() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let rules = strict_ruleset();
    let baseline = root.join("baseline.jsonl");
    fs::write(
        root.join("Existing.groovy"),
        "class Existing {\n    void run() {\n        if (ready) {\n        }\n    }\n}\n",
    )
    .expect("existing source");

    let init = binary()
        .args([
            "baseline",
            "init",
            "--file",
            baseline.to_str().expect("baseline path"),
            "--rules",
            rules.to_str().expect("rules path"),
        ])
        .arg(root)
        .output()
        .expect("baseline init");
    assert!(init.status.success(), "{init:?}");

    let clean = binary()
        .args([
            "check",
            "--config",
            rules.to_str().expect("rules path"),
            "--baseline",
            baseline.to_str().expect("baseline path"),
        ])
        .arg(root)
        .output()
        .expect("baseline check");
    assert!(clean.status.success(), "{clean:?}");

    fs::write(
        root.join("New.groovy"),
        "class New {\n    void run() {\n        if (ready) {\n        }\n    }\n}\n",
    )
    .expect("new source");
    let dirty = binary()
        .args([
            "check",
            "--config",
            rules.to_str().expect("rules path"),
            "--baseline",
            baseline.to_str().expect("baseline path"),
        ])
        .arg(root)
        .output()
        .expect("new finding");
    assert_eq!(dirty.status.code(), Some(1), "{dirty:?}");

    let update = binary()
        .args([
            "baseline",
            "update",
            "--file",
            baseline.to_str().expect("baseline path"),
            "--rules",
            rules.to_str().expect("rules path"),
        ])
        .arg(root)
        .output()
        .expect("baseline update");
    assert_eq!(update.status.code(), Some(2), "{update:?}");

    fs::remove_file(root.join("New.groovy")).expect("remove new");
    fs::remove_file(root.join("Existing.groovy")).expect("remove existing");
    fs::write(root.join("Keep.groovy"), "class Keep {}\n").expect("keep source");
    let check_again = binary()
        .args([
            "check",
            "--config",
            rules.to_str().expect("rules path"),
            "--baseline",
            baseline.to_str().expect("baseline path"),
        ])
        .arg(root)
        .output()
        .expect("stale check");
    assert_eq!(check_again.status.code(), Some(1), "{check_again:?}");

    let prune = binary()
        .args([
            "baseline",
            "update",
            "--file",
            baseline.to_str().expect("baseline path"),
            "--rules",
            rules.to_str().expect("rules path"),
        ])
        .arg(root)
        .output()
        .expect("prune");
    assert!(prune.status.success(), "{prune:?}");

    let clean_again = binary()
        .args([
            "check",
            "--config",
            rules.to_str().expect("rules path"),
            "--baseline",
            baseline.to_str().expect("baseline path"),
        ])
        .arg(root)
        .output()
        .expect("pruned check");
    assert!(clean_again.status.success(), "{clean_again:?}");
}

#[test]
fn init_refuses_to_overwrite_a_baseline() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let baseline = root.join("baseline.jsonl");
    fs::write(&baseline, "").expect("baseline");
    let output = binary()
        .args([
            "baseline",
            "init",
            "--file",
            baseline.to_str().expect("baseline path"),
            "--rules",
            strict_ruleset().to_str().expect("rules path"),
        ])
        .arg(root)
        .output()
        .expect("init");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn verify_accepts_unchanged_baseline_and_rejects_growth() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    for args in [
        vec!["init"],
        vec!["config", "user.email", "test@example.com"],
        vec!["config", "user.name", "Test"],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("git setup");
        assert!(output.status.success(), "{output:?}");
    }
    let baseline = root.join("baseline.jsonl");
    fs::write(
        &baseline,
        "{\"version\":1,\"kind\":\"lint\",\"rule\":\"R\",\"path\":\"A.groovy\",\"detail\":\"x\",\"count\":1}\n",
    )
    .expect("baseline");
    fs::write(root.join("A.groovy"), "class A {}\n").expect("source");
    for args in [vec!["add", "."], vec!["commit", "-m", "baseline"]] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("git");
        assert!(output.status.success(), "{output:?}");
    }

    let verify = |label: &str| {
        binary()
            .args([
                "baseline",
                "verify",
                "--file",
                baseline.to_str().expect("baseline"),
                "--against",
                "HEAD",
            ])
            .output()
            .unwrap_or_else(|error| panic!("{label}: {error}"))
    };
    let clean = verify("clean");
    assert!(clean.status.success(), "{clean:?}");

    fs::write(
        &baseline,
        "{\"version\":1,\"kind\":\"lint\",\"rule\":\"R\",\"path\":\"A.groovy\",\"detail\":\"x\",\"count\":1}\n\
         {\"version\":1,\"kind\":\"lint\",\"rule\":\"R2\",\"path\":\"A.groovy\",\"detail\":\"y\",\"count\":1}\n",
    )
    .expect("grow baseline");
    let grown = verify("grown");
    assert_eq!(grown.status.code(), Some(2), "{grown:?}");
}
