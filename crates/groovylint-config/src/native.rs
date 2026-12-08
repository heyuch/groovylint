//! The native `groovylint.toml` configuration format.
//!
//! ```toml
//! version = 1
//!
//! [rules]
//! EnumLiteral = "warning"
//! I18nText = { severity = "warning", properties = { strict = false } }
//! EmptyIfStatement = "off"
//!
//! [project.enums.visibility]
//! public_modules = ["component-*"]
//! shared_module_suffixes = ["-shared-models", "-client"]
//!
//! [nullcheck]
//! enabled = true
//! mode = "conservative"
//!
//! [architecture]
//! version = 1
//! ```
//!
//! The `[architecture]` table keeps the architecture format unchanged; it is
//! reserialized and handed to [`groovylint_arch::parse`], so there is still one
//! implementation of that language.

use std::path::PathBuf;

use groovylint_rules::RuleEntry;
use groovylint_semantics::{EnumVisibility, VisibilityAllow};
use toml::Value;
use toml::map::Map;

use crate::model::{
    ConfigError, NullcheckSettings, NullnessMode, ProjectSettings, ResolvedConfig, RuleSelection,
    is_disabled_severity, parse_severity,
};

/// Sections the native format understands.
const KNOWN_SECTIONS: &[&str] = &[
    "version",
    "rules",
    "project",
    "architecture",
    "nullcheck",
    "liquibase",
    "mybatis",
    "baseline",
    "analysis",
];

/// Parses the native TOML configuration.
pub fn parse(text: &str, origin: &str) -> Result<ResolvedConfig, ConfigError> {
    let value: Value = toml::from_str(text)
        .map_err(|error| ConfigError::new(format!("{origin}: invalid TOML: {error}")))?;
    let table = as_table(&value, "configuration")?;

    let mut config = ResolvedConfig::default();

    if let Some(version) = table.get("version") {
        parse_version(version, origin)?;
    }

    if let Some(rules) = table.get("rules") {
        config.rules = parse_rules(rules, origin, &mut config.warnings)?;
    }

    if let Some(project) = table.get("project") {
        config.project = parse_project(project, origin, &mut config.warnings)?;
    }

    if let Some(architecture) = table.get("architecture") {
        config.architecture = Some(parse_architecture(architecture, origin)?);
    }

    if let Some(nullcheck) = table.get("nullcheck") {
        config.nullcheck = parse_nullcheck(nullcheck, origin, &mut config.warnings)?;
    }

    if let Some(liquibase) = table.get("liquibase") {
        config.liquibase = Some(parse_liquibase(liquibase, origin, &mut config.warnings)?);
    }

    if let Some(mybatis) = table.get("mybatis") {
        config.mybatis = Some(parse_mybatis(mybatis, origin, &mut config.warnings)?);
    }

    if let Some(baseline) = table.get("baseline") {
        config.baseline = parse_baseline(baseline, origin, &mut config.warnings)?;
    }

    if let Some(analysis) = table.get("analysis") {
        config.fail_on = parse_analysis(analysis, origin, &mut config.warnings)?;
    }

    for key in table.keys() {
        if !KNOWN_SECTIONS.contains(&key.as_str()) {
            config
                .warnings
                .push(format!("{origin}: ignored unknown section `{key}`"));
        }
    }

    Ok(config)
}

fn parse_version(value: &Value, origin: &str) -> Result<(), ConfigError> {
    let version = value
        .as_integer()
        .ok_or_else(|| ConfigError::new(format!("{origin}: `version` must be an integer")))?;
    if version != 1 {
        return Err(ConfigError::new(format!(
            "{origin}: unsupported configuration version {version}; expected 1"
        )));
    }
    Ok(())
}

fn parse_rules(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<RuleSelection, ConfigError> {
    let table = as_table(value, "rules")?;
    let mut selection = RuleSelection::default();
    for (id, value) in table {
        if id == "include" {
            selection.includes = as_string_array(value, "rules.include")?
                .into_iter()
                .map(PathBuf::from)
                .collect();
            continue;
        }
        selection.insert(parse_rule(id, value, origin, warnings)?);
    }
    Ok(selection)
}

fn parse_rule(
    id: &str,
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<RuleEntry, ConfigError> {
    let path = format!("rules.{id}");
    let mut entry = RuleEntry::new(id);
    match value {
        Value::String(text) => apply_severity(&mut entry, text, &path)?,
        Value::Boolean(enabled) => entry.enabled = *enabled,
        Value::Table(table) => {
            for (key, value) in table {
                match key.as_str() {
                    "enabled" => entry.enabled = as_bool(value, &format!("{path}.enabled"))?,
                    "severity" => {
                        apply_severity(
                            &mut entry,
                            as_str(value, &format!("{path}.severity"))?,
                            &path,
                        )?;
                    }
                    "properties" => {
                        entry.properties = parse_properties(value, &format!("{path}.properties"))?;
                    }
                    other => warnings.push(format!(
                        "{origin}: ignored unknown key `{other}` in `{path}`"
                    )),
                }
            }
        }
        _ => {
            return Err(ConfigError::new(format!(
                "{origin}: `{path}` must be a severity string, a boolean or a table"
            )));
        }
    }
    Ok(entry)
}

fn parse_properties(
    value: &Value,
    path: &str,
) -> Result<groovylint_rules::RuleProperties, ConfigError> {
    let table = as_table(value, path)?;
    let mut properties = groovylint_rules::RuleProperties::new();
    for (name, value) in table {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Integer(number) => number.to_string(),
            Value::Float(number) => number.to_string(),
            Value::Boolean(flag) => flag.to_string(),
            _ => {
                return Err(ConfigError::new(format!(
                    "{path}.{name}: rule properties must be scalars"
                )));
            }
        };
        properties.insert(name.clone(), text);
    }
    Ok(properties)
}

fn apply_severity(entry: &mut RuleEntry, value: &str, path: &str) -> Result<(), ConfigError> {
    if is_disabled_severity(value) {
        entry.enabled = false;
        return Ok(());
    }
    let Some(severity) = parse_severity(value) else {
        return Err(ConfigError::new(format!(
            "`{path}` must be one of off, info, warning or error, got `{value}`"
        )));
    };
    entry.enabled = true;
    entry.severity = Some(severity);
    Ok(())
}

fn parse_project(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<ProjectSettings, ConfigError> {
    let table = as_table(value, "project")?;
    let mut settings = ProjectSettings::default();
    for key in table.keys() {
        if key != "enums" {
            warnings.push(format!("{origin}: ignored unknown section `project.{key}`"));
        }
    }
    let Some(enums) = table.get("enums") else {
        return Ok(settings);
    };
    let enums = as_table(enums, "project.enums")?;
    for key in enums.keys() {
        if key != "visibility" {
            warnings.push(format!(
                "{origin}: ignored unknown section `project.enums.{key}`"
            ));
        }
    }
    let Some(visibility) = enums.get("visibility") else {
        return Ok(settings);
    };
    settings.enum_visibility = parse_visibility(visibility, origin, warnings)?;
    Ok(settings)
}

fn parse_visibility(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<EnumVisibility, ConfigError> {
    let table = as_table(value, "project.enums.visibility")?;
    let mut visibility = EnumVisibility::default();
    for (key, value) in table {
        match key.as_str() {
            "public_modules" => {
                visibility.public_modules =
                    as_string_array(value, "project.enums.visibility.public_modules")?;
            }
            "shared_module_suffixes" => {
                visibility.shared_module_suffixes =
                    as_string_array(value, "project.enums.visibility.shared_module_suffixes")?;
            }
            "allow" => {
                visibility.allows = parse_allows(value)?;
            }
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `project.enums.visibility`"
            )),
        }
    }
    Ok(visibility)
}

fn parse_allows(value: &Value) -> Result<Vec<VisibilityAllow>, ConfigError> {
    let entries = value.as_array().ok_or_else(|| {
        ConfigError::new("`project.enums.visibility.allow` must be an array of tables")
    })?;
    let mut allows = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let path = format!("project.enums.visibility.allow[{index}]");
        let table = as_table(entry, &path)?;
        let from = table
            .get("from")
            .ok_or_else(|| ConfigError::new(format!("`{path}` is missing `from`")))?;
        let from = as_str(from, &format!("{path}.from"))?.to_string();
        let modules = table
            .get("modules")
            .ok_or_else(|| ConfigError::new(format!("`{path}` is missing `modules`")))?;
        let modules = as_string_array(modules, &format!("{path}.modules"))?;
        allows.push(VisibilityAllow { from, modules });
    }
    Ok(allows)
}

fn parse_architecture(
    value: &Value,
    origin: &str,
) -> Result<groovylint_arch::ArchConfig, ConfigError> {
    let text = toml::to_string(value).map_err(|error| {
        ConfigError::new(format!("{origin}: cannot read `[architecture]`: {error}"))
    })?;
    groovylint_arch::parse(&text)
        .map_err(|error| ConfigError::new(format!("{origin}: architecture: {error}")))
}

fn parse_nullcheck(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<NullcheckSettings, ConfigError> {
    let table = as_table(value, "nullcheck")?;
    let mut settings = NullcheckSettings {
        enabled: true,
        ..NullcheckSettings::default()
    };
    for (key, value) in table {
        match key.as_str() {
            "enabled" => settings.enabled = as_bool(value, "nullcheck.enabled")?,
            "mode" => {
                let text = as_str(value, "nullcheck.mode")?;
                settings.mode = NullnessMode::parse(text).ok_or_else(|| {
                    ConfigError::new(format!(
                        "`nullcheck.mode` must be conservative, inferred or strict, got `{text}`"
                    ))
                })?;
            }
            "contracts" => {
                settings.contracts = Some(PathBuf::from(as_str(value, "nullcheck.contracts")?));
            }
            "marked_only" => settings.marked_only = as_bool(value, "nullcheck.marked_only")?,
            "initialization_check" => {
                settings.initialization_check = as_bool(value, "nullcheck.initialization_check")?;
            }
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `[nullcheck]`"
            )),
        }
    }
    Ok(settings)
}

fn parse_liquibase(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<groovylint_resources::LiquibaseSettings, ConfigError> {
    use groovylint_resources::LiquibaseSettings;

    let table = as_table(value, "liquibase")?;
    let mut settings = LiquibaseSettings::default();
    for (key, value) in table {
        match key.as_str() {
            "include_rollback" => {
                settings.include_rollback = as_bool(value, "liquibase.include_rollback")?;
            }
            "severity" => {
                let text = as_str(value, "liquibase.severity")?;
                settings.severity = Some(parse_severity(text).ok_or_else(|| {
                    ConfigError::new(format!(
                        "`liquibase.severity` must be info, warning or error, got `{text}`"
                    ))
                })?);
            }
            "forbid" => {
                let entries = value.as_array().ok_or_else(|| {
                    ConfigError::new("`liquibase.forbid` must be an array of tables")
                })?;
                for (index, entry) in entries.iter().enumerate() {
                    settings.forbid.push(parse_forbid(entry, index)?);
                }
            }
            "require" => {
                let entries = value.as_array().ok_or_else(|| {
                    ConfigError::new("`liquibase.require` must be an array of tables")
                })?;
                for (index, entry) in entries.iter().enumerate() {
                    settings.require.push(parse_require(entry, index)?);
                }
            }
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `[liquibase]`"
            )),
        }
    }
    Ok(settings)
}

fn parse_require(
    value: &Value,
    index: usize,
) -> Result<groovylint_resources::RequirePattern, ConfigError> {
    use groovylint_resources::RequirePattern;

    let path = format!("liquibase.require[{index}]");
    let table = as_table(value, &path)?;
    let mut rule = RequirePattern {
        element: String::new(),
        attribute: None,
        value: None,
        under: None,
        required_attribute: String::new(),
        required_value: String::new(),
        case_insensitive: false,
    };
    for (key, value) in table {
        let field = format!("{path}.{key}");
        match key.as_str() {
            "element" => rule.element = as_str(value, &field)?.to_string(),
            "attribute" => rule.attribute = Some(as_str(value, &field)?.to_string()),
            "value" => rule.value = Some(as_str(value, &field)?.to_string()),
            "under" => rule.under = Some(as_str(value, &field)?.to_string()),
            "case_insensitive" => rule.case_insensitive = as_bool(value, &field)?,
            "required_attribute" => {
                rule.required_attribute = as_str(value, &field)?.to_string();
            }
            "required_value" => rule.required_value = as_str(value, &field)?.to_string(),
            other => {
                return Err(ConfigError::new(format!(
                    "{field}: unknown key `{other}` in a liquibase require pattern"
                )));
            }
        }
    }
    if rule.element.is_empty()
        || rule.required_attribute.is_empty()
        || rule.required_value.is_empty()
    {
        return Err(ConfigError::new(format!(
            "{path}: `element`, `required_attribute` and `required_value` are required"
        )));
    }
    Ok(rule)
}

fn parse_mybatis(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<groovylint_resources::MybatisSettings, ConfigError> {
    let table = as_table(value, "mybatis")?;
    let mut settings = groovylint_resources::MybatisSettings::default();
    for (key, value) in table {
        match key.as_str() {
            "forbid" => {
                let entries = value.as_array().ok_or_else(|| {
                    ConfigError::new("`mybatis.forbid` must be an array of strings")
                })?;
                for (index, entry) in entries.iter().enumerate() {
                    let field = format!("mybatis.forbid[{index}]");
                    settings.forbid.push(as_str(entry, &field)?.to_string());
                }
            }
            "sql_literals" => {
                settings.sql_literals = as_bool(value, "mybatis.sql_literals")?;
            }
            "allow_literals" => {
                let entries = value.as_array().ok_or_else(|| {
                    ConfigError::new("`mybatis.allow_literals` must be an array of strings")
                })?;
                for (index, entry) in entries.iter().enumerate() {
                    let field = format!("mybatis.allow_literals[{index}]");
                    settings
                        .allow_literals
                        .push(as_str(entry, &field)?.to_string());
                }
            }
            "severity" => {
                let text = as_str(value, "mybatis.severity")?;
                settings.severity = Some(parse_severity(text).ok_or_else(|| {
                    ConfigError::new(format!(
                        "`mybatis.severity` must be info, warning or error, got `{text}`"
                    ))
                })?);
            }
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `[mybatis]`"
            )),
        }
    }
    Ok(settings)
}

fn parse_forbid(
    value: &Value,
    index: usize,
) -> Result<groovylint_resources::ForbidPattern, ConfigError> {
    use groovylint_resources::ForbidPattern;

    let path = format!("liquibase.forbid[{index}]");
    let table = as_table(value, &path)?;
    let mut pattern = ForbidPattern {
        element: String::new(),
        attribute: None,
        value: None,
        under: None,
        note: None,
    };
    for (key, value) in table {
        let field = format!("{path}.{key}");
        match key.as_str() {
            "element" => pattern.element = as_str(value, &field)?.to_string(),
            "attribute" => pattern.attribute = Some(as_str(value, &field)?.to_string()),
            "value" => pattern.value = Some(as_str(value, &field)?.to_string()),
            "under" => pattern.under = Some(as_str(value, &field)?.to_string()),
            "note" => pattern.note = Some(as_str(value, &field)?.to_string()),
            other => {
                return Err(ConfigError::new(format!(
                    "{field}: unknown key `{other}` in a liquibase forbid pattern"
                )));
            }
        }
    }
    if pattern.element.is_empty() {
        return Err(ConfigError::new(format!("{path}: missing `element`")));
    }
    Ok(pattern)
}

fn parse_analysis(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<groovylint_core::Severity>, ConfigError> {
    let table = as_table(value, "analysis")?;
    let mut fail_on = None;
    for (key, value) in table {
        match key.as_str() {
            "fail_on" => {
                let text = as_str(value, "analysis.fail_on")?;
                fail_on = Some(parse_severity(text).ok_or_else(|| {
                    ConfigError::new(format!(
                        "`analysis.fail_on` must be info, warning or error, got `{text}`"
                    ))
                })?);
            }
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `[analysis]`"
            )),
        }
    }
    Ok(fail_on)
}

fn parse_baseline(
    value: &Value,
    origin: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<PathBuf>, ConfigError> {
    let table = as_table(value, "baseline")?;
    let mut file = None;
    for (key, value) in table {
        match key.as_str() {
            "file" => file = Some(PathBuf::from(as_str(value, "baseline.file")?)),
            other => warnings.push(format!(
                "{origin}: ignored unknown key `{other}` in `[baseline]`"
            )),
        }
    }
    Ok(file)
}

fn as_table<'a>(value: &'a Value, path: &str) -> Result<&'a Map<String, Value>, ConfigError> {
    value
        .as_table()
        .ok_or_else(|| ConfigError::new(format!("`{path}` must be a table")))
}

fn as_str<'a>(value: &'a Value, path: &str) -> Result<&'a str, ConfigError> {
    value
        .as_str()
        .ok_or_else(|| ConfigError::new(format!("`{path}` must be a string")))
}

fn as_bool(value: &Value, path: &str) -> Result<bool, ConfigError> {
    value
        .as_bool()
        .ok_or_else(|| ConfigError::new(format!("`{path}` must be a boolean")))
}

fn as_string_array(value: &Value, path: &str) -> Result<Vec<String>, ConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| ConfigError::new(format!("`{path}` must be an array of strings")))?;
    let mut strings = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .ok_or_else(|| ConfigError::new(format!("`{path}` must contain only strings")))?;
        strings.push(text.to_string());
    }
    Ok(strings)
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::is_legacy_architecture;

    const NATIVE: &str = r#"
version = 1

[rules]
EmptyIfStatement = "warning"
UnnecessarySemicolon = "off"
EnumLiteral = { severity = "error", properties = { scope = "module" } }
I18nText = true

[project.enums.visibility]
public_modules = ["component-*"]
shared_module_suffixes = ["-shared-models", "-client"]

[[project.enums.visibility.allow]]
from = "policy:*"
modules = ["claim:claim-shared-models"]

[nullcheck]
enabled = true
mode = "inferred"
contracts = "contracts.toml"
marked_only = true

[baseline]
file = ".groovylint/baseline.jsonl"
"#;

    #[test]
    fn parses_liquibase_policy() {
        let text = r#"
version = 1

[liquibase]
include_rollback = false
severity = "warning"

[[liquibase.forbid]]
element = "sql"
note = "不允许 raw SQL"

[[liquibase.forbid]]
element = "column"
attribute = "defaultValue"
value = "0"
under = "addColumn"

[[liquibase.require]]
element = "column"
attribute = "name"
value = "tenant_code"
required_attribute = "type"
required_value = "varchar(20)"
"#;
        let config = parse(text, "groovylint.toml").expect("config should parse");
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        let liquibase = config.liquibase.clone().expect("liquibase section");
        assert!(!liquibase.include_rollback);
        assert_eq!(liquibase.forbid.len(), 2);
        assert_eq!(liquibase.forbid[0].id(), "sql");
        assert_eq!(liquibase.forbid[1].id(), "column@defaultValue<addColumn");
        assert_eq!(liquibase.forbid[1].value.as_deref(), Some("0"));
        assert_eq!(liquibase.require.len(), 1);
        assert_eq!(liquibase.require[0].required_attribute, "type");
        assert!(config.has_analyzer());
    }

    #[test]
    fn parses_mybatis_policy() {
        let text = r#"
version = 1

[mybatis]
severity = "warning"
forbid = ["delete"]
sql_literals = true
allow_literals = ["%x%", "INACTIVE"]
"#;
        let config = parse(text, "groovylint.toml").expect("config should parse");
        let mybatis = config.mybatis.clone().expect("mybatis section");
        assert_eq!(mybatis.forbid, vec!["delete".to_string()]);
        assert!(mybatis.sql_literals);
        assert_eq!(mybatis.allow_literals.len(), 2);
        assert!(config.has_analyzer());
    }

    #[test]
    fn parses_the_native_format() {
        let config = parse(NATIVE, "groovylint.toml").expect("config should parse");
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);

        assert_eq!(config.rules.len(), 4);
        let enabled: Vec<_> = config
            .rules
            .rules
            .iter()
            .filter(|rule| rule.enabled)
            .map(|rule| rule.id.as_str())
            .collect();
        assert_eq!(enabled, vec!["EmptyIfStatement", "EnumLiteral", "I18nText"]);

        let enum_literal = config
            .rules
            .rules
            .iter()
            .find(|rule| rule.id == "EnumLiteral")
            .expect("EnumLiteral");
        assert_eq!(
            enum_literal.severity,
            Some(groovylint_core::Severity::Error)
        );
        assert_eq!(
            enum_literal.properties.get("scope").map(String::as_str),
            Some("module")
        );

        let visibility = &config.project.enum_visibility;
        assert_eq!(visibility.public_modules, vec!["component-*"]);
        assert_eq!(
            visibility.shared_module_suffixes,
            vec!["-shared-models", "-client"]
        );
        assert_eq!(visibility.allows.len(), 1);

        assert!(config.nullcheck.enabled);
        assert_eq!(config.nullcheck.mode, crate::NullnessMode::Inferred);
        assert!(config.nullcheck.marked_only);
        assert_eq!(
            config.baseline.as_deref(),
            Some(std::path::Path::new(".groovylint/baseline.jsonl"))
        );
    }

    #[test]
    fn embeds_the_architecture_language() {
        let config = parse(
            r#"
version = 1

[architecture]
version = 1

[architecture.targets.api]
type = "module"
name = "*-api"

[[architecture.rule]]
id = "api-acyclic"
target = { type = "module", path = "**" }

[architecture.rule.must]
acyclic = true
"#,
            "groovylint.toml",
        )
        .expect("config should parse");
        assert!(config.architecture.is_some());
    }

    #[test]
    fn rejects_an_unsupported_version() {
        let error = parse("version = 2\n", "groovylint.toml").expect_err("version 2");
        assert!(
            error
                .to_string()
                .contains("unsupported configuration version")
        );
    }

    #[test]
    fn rejects_an_unknown_severity() {
        let error = parse("[rules]\nEnumLiteral = \"loud\"\n", "groovylint.toml")
            .expect_err("unknown severity");
        assert!(error.to_string().contains("off, info, warning or error"));
    }

    #[test]
    fn warns_about_unknown_keys_instead_of_failing() {
        let config = parse(
            "[rules]\nEnumLiteral = { severity = \"warning\", noise = 3 }\n",
            "groovylint.toml",
        )
        .expect("config should parse");
        assert_eq!(config.warnings.len(), 1);
        assert!(config.warnings[0].contains("noise"));
    }

    #[test]
    fn detects_a_standalone_architecture_document() {
        let architecture: toml::Value =
            toml::from_str("version = 1\n[targets.api]\ntype = \"module\"\nname = \"*-api\"\n")
                .expect("toml");
        assert!(is_legacy_architecture(&architecture));

        let native: toml::Value =
            toml::from_str("version = 1\n[rules]\nEnumLiteral = \"warning\"\n").expect("toml");
        assert!(!is_legacy_architecture(&native));
    }
}

#[cfg(test)]
mod include_tests {
    use std::fs;

    use crate::{Loaded, load_any};

    #[test]
    fn merges_an_included_ruleset_without_overriding_local_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ruleset = dir.path().join("base.xml");
        fs::write(
            &ruleset,
            r#"<ruleset>
  <rule class="org.codenarc.rule.basic.EmptyIfStatementRule"/>
  <rule class="org.codenarc.rule.basic.EmptyElseBlockRule">
    <property name="priority" value="2"/>
  </rule>
</ruleset>"#,
        )
        .expect("ruleset");

        let config = dir.path().join("groovylint.toml");
        fs::write(
            &config,
            r#"
version = 1

[rules]
include = ["base.xml"]
EmptyIfStatement = "error"
EnumLiteral = "warning"
"#,
        )
        .expect("config");

        let Loaded::Config(loaded) = load_any(&config).expect("config should load") else {
            panic!("expected a configuration");
        };
        let ids: Vec<&str> = loaded
            .rules
            .rules
            .iter()
            .map(|rule| rule.id.as_str())
            .collect();
        assert!(ids.contains(&"EnumLiteral"), "{ids:?}");
        assert!(
            ids.contains(&"org.codenarc.rule.basic.EmptyElseBlockRule"),
            "{ids:?}"
        );
        let empty_if = loaded
            .rules
            .rules
            .iter()
            .find(|rule| rule.id == "EmptyIfStatement")
            .expect("EmptyIfStatement");
        assert_eq!(empty_if.severity, Some(groovylint_core::Severity::Error));
        let else_block = loaded
            .rules
            .rules
            .iter()
            .find(|rule| rule.id.ends_with("EmptyElseBlockRule"))
            .expect("included rule");
        assert_eq!(
            else_block.properties.get("priority").map(String::as_str),
            Some("2")
        );
    }

    #[test]
    fn rejects_include_cycles() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = dir.path().join("a.toml");
        let second = dir.path().join("b.toml");
        fs::write(&first, "version = 1\n[rules]\ninclude = [\"b.toml\"]\n").expect("a");
        fs::write(&second, "version = 1\n[rules]\ninclude = [\"a.toml\"]\n").expect("b");
        let error = load_any(&first).expect_err("cycle");
        assert!(error.to_string().contains("include cycle"), "{error}");
    }

    #[test]
    fn rejects_a_missing_include() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("groovylint.toml");
        fs::write(
            &config,
            "version = 1\n[rules]\ninclude = [\"missing.xml\"]\n",
        )
        .expect("config");
        let error = load_any(&config).expect_err("missing include");
        assert!(error.to_string().contains("cannot be read"), "{error}");
    }
}
