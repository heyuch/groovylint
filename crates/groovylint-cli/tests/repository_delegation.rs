//! Service methods that only validate and delegate to a repository query.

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
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("project");
        let sources = root.join("domain/src/main/groovy/com/acme");
        fs::create_dir_all(&sources).expect("dirs");
        fs::write(
            root.join("domain/build.gradle"),
            "plugins { id 'groovy' }\n",
        )
        .expect("build");
        fs::write(
            root.join("groovylint.toml"),
            "version = 1\n[rules]\nRepositoryDelegation = \"warning\"\n",
        )
        .expect("config");
        fs::write(
            sources.join("CustomerScheduleRepository.groovy"),
            "package com.acme\ninterface CustomerScheduleRepository {\n    String loadCustomerSchedule(String id)\n}\n",
        )
        .expect("repository");
        fs::write(
            sources.join("MetadataClient.groovy"),
            "package com.acme\ninterface MetadataClient {\n    String loadFields(String id)\n}\n",
        )
        .expect("client");
        fs::write(
            sources.join("CustomerAssetConfigurationService.groovy"),
            "package com.acme\n\
             class CustomerAssetConfigurationService {\n\
                 CustomerScheduleRepository customerScheduleRepository\n\
                 MetadataClient metadataClient\n\
                 String loadCustomerAssetConfiguration(String id) {\n\
                     SysParamAssert.notEmpty(id, 'id is required')\n\
                     return customerScheduleRepository.loadCustomerSchedule(id)\n\
                 }\n\
                 String withLogic(String id) {\n\
                     String value = customerScheduleRepository.loadCustomerSchedule(id)\n\
                     return value.trim()\n\
                 }\n\
                 String fromClient(String id) {\n\
                     return metadataClient.loadFields(id)\n\
                 }\n\
             }\n",
        )
        .expect("service");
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

#[test]
fn reports_only_the_pure_repository_delegation() {
    let project = Project::new();
    let output = project.check();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let mut reported = Vec::new();
    for file in json["files"].as_array().expect("files") {
        for diagnostic in file["diagnostics"].as_array().expect("diagnostics") {
            if diagnostic["rule"] == "RepositoryDelegation" {
                reported.push((
                    file["path"].as_str().expect("path").to_string(),
                    diagnostic["start"]["line"].as_u64().expect("line"),
                    diagnostic["message"].as_str().expect("message").to_string(),
                ));
            }
        }
    }
    assert_eq!(reported.len(), 1, "{reported:?}");
    assert!(
        reported[0]
            .0
            .ends_with("CustomerAssetConfigurationService.groovy")
    );
    assert_eq!(reported[0].1, 5);
    assert!(
        reported[0].2.contains("loadCustomerSchedule"),
        "{reported:?}"
    );
}
