use std::fs;
use std::path::Path;

use groovylint_arch::{Project, check, collect, module_for, parse as parse_config};
use groovylint_core::SourceFile;
use groovylint_syntax::parser::parse;

const CONFIG: &str = r#"
version = 1

[targets]
api         = { type = "module", name = "*-api" }
application = { type = "module", name = "*-application" }
domain      = { type = "module", name = "*-domain" }
infra       = { type = "module", name = "*-infra" }
shared      = { type = "module", name = "*-shared-models" }

[[structure.group]]
id      = "biz"
match   = { type = "module", path = "*" }
require = { roles = ["domain"] }
because = "business roots share the same child shape"

  [[structure.group.role]]
  id      = "api"
  target  = "api"
  required = true
  max     = 1
  because = "api may use application and shared models"
  depends = ["self.application", "self.shared", "peer.shared"]

  [[structure.group.role]]
  id      = "application"
  target  = "application"
  required = true
  max     = 1
  depends = ["self.domain", "self.infra", "self.shared", "peer.shared"]

  [[structure.group.role]]
  id      = "domain"
  target  = "domain"
  required = true
  max     = 1
  depends = ["self.shared"]

  [[structure.group.role]]
  id      = "infra"
  target  = "infra"
  required = true
  max     = 1
  depends = ["self.domain", "self.shared", "peer.shared"]

  [[structure.group.role]]
  id      = "shared"
  target  = "shared"
  required = true
  max     = 1
  depends = []
"#;

fn project(root: &Path, sources: &[(&str, &str)]) -> Project {
    let mut facts = Vec::new();
    for (relative, text) in sources {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).expect("dirs");
        fs::write(&path, text).expect("source");
        if !path.parent().unwrap().join("build.gradle").exists() {
            // Ensure the nearest module directory exists as a Gradle module.
        }
        let source = SourceFile::new(path.clone(), *text);
        let parsed = parse(source.text()).expect("parse");
        let module = module_for(&path, root);
        facts.push(collect(&path, &module, &parsed.script));
    }
    Project::new(root, facts)
}

#[test]
fn binds_group_roles_and_checks_self_peer_dependencies() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    for module in [
        "policy",
        "policy/policy-api",
        "policy/policy-application",
        "policy/policy-domain",
        "policy/policy-infra",
        "policy/policy-shared-models",
        "claim",
        "claim/claim-api",
        "claim/claim-application",
        "claim/claim-domain",
        "claim/claim-infra",
        "claim/claim-shared-models",
    ] {
        fs::create_dir_all(root.join(module)).expect("module dir");
        fs::write(root.join(module).join("build.gradle"), "").expect("build file");
    }
    let sources = [
        (
            "policy/policy-domain/src/main/groovy/policy/domain/PolicyDomain.groovy",
            "package policy.domain\nclass PolicyDomain {}\n",
        ),
        (
            "claim/claim-domain/src/main/groovy/claim/domain/ClaimDomain.groovy",
            "package claim.domain\nclass ClaimDomain {}\n",
        ),
        (
            "policy/policy-application/src/main/groovy/policy/application/PolicyApplication.groovy",
            "package policy.application\nclass PolicyApplication {}\n",
        ),
        (
            "claim/claim-shared-models/src/main/groovy/claim/shared/ClaimShared.groovy",
            "package claim.shared\nclass ClaimShared {}\n",
        ),
        (
            "policy/policy-infra/src/main/groovy/policy/infra/PolicyInfra.groovy",
            "package policy.infra\nclass PolicyInfra {}\n",
        ),
        (
            "policy/policy-shared-models/src/main/groovy/policy/shared/PolicyShared.groovy",
            "package policy.shared\nclass PolicyShared {}\n",
        ),
        (
            "claim/claim-api/src/main/groovy/claim/api/ClaimApi.groovy",
            "package claim.api\nclass ClaimApi {}\n",
        ),
        (
            "claim/claim-application/src/main/groovy/claim/application/ClaimApplication.groovy",
            "package claim.application\nclass ClaimApplication {}\n",
        ),
        (
            "claim/claim-infra/src/main/groovy/claim/infra/ClaimInfra.groovy",
            "package claim.infra\nclass ClaimInfra {}\n",
        ),
        (
            "policy/policy-api/src/main/groovy/policy/api/PolicyApi.groovy",
            "package policy.api\nimport policy.application.PolicyApplication\nimport claim.domain.ClaimDomain\nimport claim.shared.ClaimShared\nclass PolicyApi {\n  PolicyApplication ok\n  ClaimDomain denied\n  ClaimShared shared\n}\n",
        ),
    ];
    let project = project(root, &sources);
    let config = parse_config(CONFIG).expect("config");
    let findings = check(&config, &project);
    let structure: Vec<_> = findings
        .iter()
        .filter(|finding| finding.rule == "structure:biz")
        .collect();
    assert!(
        structure
            .iter()
            .any(|finding| finding.message.contains("ClaimDomain")),
        "cross-group domain must be denied: {findings:?}"
    );
    assert!(
        !structure
            .iter()
            .any(|finding| finding.message.contains("PolicyApplication")),
        "self.application must be allowed: {findings:?}"
    );
    assert!(
        !structure
            .iter()
            .any(|finding| finding.message.contains("ClaimShared")),
        "peer.shared must be allowed: {findings:?}"
    );
}
