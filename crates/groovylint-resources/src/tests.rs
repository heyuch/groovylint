use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::*;

fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("/repo/mod/src/main/resources/db-scripts/{name}"))
}

fn file(name: &str, text: &str) -> ResourceFile {
    ResourceFile {
        path: path(name),
        display: name.to_string(),
        module: "m".to_string(),
        text: text.to_string(),
    }
}

fn file_in(module: &str, name: &str, text: &str) -> ResourceFile {
    ResourceFile {
        path: path(name),
        display: name.to_string(),
        module: module.to_string(),
        text: text.to_string(),
    }
}

fn settings(include_rollback: bool) -> LiquibaseSettings {
    LiquibaseSettings {
        forbid: vec![
            ForbidPattern {
                element: "sql".to_string(),
                attribute: None,
                value: None,
                under: None,
                note: Some("不允许 raw SQL".to_string()),
            },
            ForbidPattern {
                element: "delete".to_string(),
                attribute: None,
                value: None,
                under: None,
                note: None,
            },
        ],
        include_rollback,
        severity: None,
        ..LiquibaseSettings::default()
    }
}

fn selected(names: &[&str]) -> BTreeSet<PathBuf> {
    names.iter().map(|name| path(name)).collect()
}

#[test]
fn reports_forbidden_elements_with_the_change_set() {
    let files = [file(
        "a.xml",
        "<databaseChangeLog><changeSet id=\"1\"><sql>x</sql><delete/></changeSet></databaseChangeLog>",
    )];
    let findings = check_liquibase(&files, &selected(&["a.xml"]), &settings(false));
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].rule, "sql");
    assert!(
        findings[0].message.contains("（changeSet 1）"),
        "{}",
        findings[0].message
    );
    assert_eq!(findings[1].rule, "delete");
}

#[test]
fn skips_rollback_unless_asked() {
    let files = [file(
        "a.xml",
        "<databaseChangeLog><changeSet id=\"1\"><rollback><sql>x</sql></rollback></changeSet></databaseChangeLog>",
    )];
    let quiet = check_liquibase(&files, &selected(&["a.xml"]), &settings(false));
    assert!(quiet.is_empty(), "{quiet:?}");
    let loud = check_liquibase(&files, &selected(&["a.xml"]), &settings(true));
    assert_eq!(loud.len(), 1);
}

#[test]
fn suppression_clears_after_the_next_element() {
    let files = [file(
        "a.xml",
        "<databaseChangeLog>\n\
         <!-- static-checks-disable-next * reason: legacy -->\n\
         <changeSet id=\"1\"><sql>x</sql></changeSet>\n\
         <changeSet id=\"2\"><sql>y</sql></changeSet>\n\
         </databaseChangeLog>",
    )];
    let findings = check_liquibase(&files, &selected(&["a.xml"]), &settings(false));
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].message.contains("changeSet 2"),
        "{}",
        findings[0].message
    );
}

#[test]
fn suppression_without_reason_is_reported() {
    let files = [file(
        "a.xml",
        "<databaseChangeLog>\n<!-- static-checks-disable-next sql -->\n<sql/>\n</databaseChangeLog>",
    )];
    let findings = check_liquibase(&files, &selected(&["a.xml"]), &settings(false));
    let rules: Vec<&str> = findings
        .iter()
        .map(|finding| finding.rule.as_str())
        .collect();
    assert!(rules.contains(&"suppression-without-reason"), "{rules:?}");
    assert!(rules.contains(&"sql"), "{rules:?}");
}

#[test]
fn a_table_in_two_changelogs_is_reported_on_the_selected_file_only() {
    let files = [
        file(
            "a.xml",
            "<databaseChangeLog><changeSet id=\"1\"><createTable tableName=\"address\"/></changeSet></databaseChangeLog>",
        ),
        file(
            "b.xml",
            "<databaseChangeLog><changeSet id=\"2\"><addColumn tableName=\"address\"/></changeSet></databaseChangeLog>",
        ),
    ];
    let findings = check_liquibase(&files, &selected(&["b.xml"]), &settings(false));
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, "table-in-multiple-files");
    assert_eq!(findings[0].path, path("b.xml"));
    assert!(
        findings[0].message.contains("a.xml"),
        "{}",
        findings[0].message
    );
}

#[test]
fn two_modules_with_the_same_table_are_reported_separately() {
    let files = [
        file_in(
            "a",
            "a.xml",
            "<databaseChangeLog><changeSet id=\"1\"><createTable tableName=\"address\"/></changeSet></databaseChangeLog>",
        ),
        file_in(
            "b",
            "b.xml",
            "<databaseChangeLog><changeSet id=\"2\"><addColumn tableName=\"address\"/></changeSet></databaseChangeLog>",
        ),
    ];
    let findings = check_liquibase(&files, &selected(&["a.xml", "b.xml"]), &settings(false));
    assert!(
        findings
            .iter()
            .all(|finding| finding.rule != "table-in-multiple-files"),
        "{findings:?}"
    );
}

#[test]
fn the_same_table_in_one_file_is_not_a_finding() {
    let files = [file(
        "a.xml",
        "<databaseChangeLog><changeSet id=\"1\"><createTable tableName=\"address\"/><addColumn tableName=\"address\"/></changeSet></databaseChangeLog>",
    )];
    let findings = check_liquibase(&files, &selected(&["a.xml"]), &settings(false));
    assert!(
        findings
            .iter()
            .all(|finding| finding.rule != "table-in-multiple-files")
    );
}

#[test]
fn orphans_need_a_schema_root_and_include_tracking() {
    let files = [
        file(
            "-schema.xml",
            "<databaseChangeLog><include file=\"a.xml\"/></databaseChangeLog>",
        ),
        file("a.xml", "<databaseChangeLog/>"),
        file("b.xml", "<databaseChangeLog/>"),
    ];
    let findings = check_liquibase(
        &files,
        &selected(&["a.xml", "b.xml", "-schema.xml"]),
        &settings(false),
    );
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, "not-included");
    assert_eq!(findings[0].path, path("b.xml"));
}

#[test]
fn include_all_covers_everything_below_the_prefix() {
    let files = [
        file(
            "-schema.xml",
            "<databaseChangeLog><includeAll path=\"db-dml\"/></databaseChangeLog>",
        ),
        file("db-dml/a.xml", "<databaseChangeLog/>"),
    ];
    let findings = check_liquibase(&files, &selected(&["db-dml/a.xml"]), &settings(false));
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn classpath_and_relative_include_spellings_are_normalised() {
    let files = [
        file(
            "-schema.xml",
            "<databaseChangeLog><include file=\"classpath:db-scripts/db-ddl/a.xml\"/></databaseChangeLog>",
        ),
        file("db-ddl/a.xml", "<databaseChangeLog/>"),
        file(
            "db-ddl/root.xml",
            "<databaseChangeLog><include file=\"a.xml\" relativeToChangelogFile=\"true\"/></databaseChangeLog>",
        ),
    ];
    let findings = check_liquibase(
        &files,
        &selected(&["db-ddl/a.xml", "-schema.xml"]),
        &settings(false),
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn attribute_patterns_match_under_and_value() {
    let settings = LiquibaseSettings {
        forbid: vec![ForbidPattern {
            element: "column".to_string(),
            attribute: Some("defaultValue".to_string()),
            value: Some("0".to_string()),
            under: Some("addColumn".to_string()),
            note: None,
        }],
        include_rollback: false,
        severity: None,
        ..LiquibaseSettings::default()
    };
    let files = [file(
        "a.xml",
        "<databaseChangeLog><addColumn><column defaultValue=\"0\"/></addColumn><column defaultValue=\"0\"/></databaseChangeLog>",
    )];
    let findings = check_liquibase(&files, &selected(&["a.xml"]), &settings);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, "column@defaultValue<addColumn");
}

#[test]
fn paths_outside_db_scripts_have_no_key() {
    assert_eq!(
        key_of(Path::new("/repo/mod/src/main/resources/db-scripts/a.xml")),
        Some("a.xml".to_string())
    );
    assert_eq!(
        key_of(Path::new("/repo/mod/src/main/resources/other.xml")),
        None
    );
}

#[test]
fn mybatis_delete_and_sql_literals_are_reported() {
    let settings = MybatisSettings {
        forbid: vec!["delete".to_string()],
        sql_literals: true,
        allow_literals: vec!["%x%".to_string()],
        severity: None,
    };
    let files = [ResourceFile {
        path: PathBuf::from("/repo/mod/src/main/resources/mapper/CustomerAssetPOMapper.xml"),
        display: "mod/src/main/resources/mapper/CustomerAssetPOMapper.xml".to_string(),
        module: "mod".to_string(),
        text: "<mapper><delete id=\"d\">delete from t</delete><select id=\"s\">select * from t where status = 'INACTIVE' and name like '%x%'</select></mapper>".to_string(),
    }];
    let selected: BTreeSet<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
    let findings = check_mybatis(&files, &selected, &settings);
    let rules: Vec<&str> = findings
        .iter()
        .map(|finding| finding.rule.as_str())
        .collect();
    assert_eq!(rules, vec!["mybatis.delete", "sql-literal"], "{findings:?}");
    assert!(findings[1].message.contains("INACTIVE"));
}

#[test]
fn mybatis_literals_can_be_allowed() {
    let settings = MybatisSettings {
        forbid: Vec::new(),
        sql_literals: true,
        allow_literals: vec!["%x%".to_string(), "INACTIVE".to_string()],
        severity: None,
    };
    let files = [ResourceFile {
        path: PathBuf::from("/repo/mod/src/main/resources/mapper/A.xml"),
        display: "mod/src/main/resources/mapper/A.xml".to_string(),
        module: "mod".to_string(),
        text: "<mapper><select>select * from t where status = 'INACTIVE' and name like '%x%'</select></mapper>".to_string(),
    }];
    let selected: BTreeSet<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
    let findings = check_mybatis(&files, &selected, &settings);
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn liquibase_require_checks_a_required_attribute_value() {
    let settings = LiquibaseSettings {
        require: vec![RequirePattern {
            element: "column".to_string(),
            attribute: Some("name".to_string()),
            value: Some("tenant_code".to_string()),
            under: Some("createTable".to_string()),
            required_attribute: "type".to_string(),
            required_value: "varchar(20)".to_string(),
            case_insensitive: true,
        }],
        ..LiquibaseSettings::default()
    };
    let files = [
        file(
            "bad.xml",
            "<databaseChangeLog><createTable><column name=\"tenant_code\" type=\"varchar(50)\"/></createTable></databaseChangeLog>",
        ),
        file(
            "good.xml",
            "<databaseChangeLog><createTable><column name=\"tenant_code\" type=\"VARCHAR(20)\"/></createTable></databaseChangeLog>",
        ),
        file(
            "index.xml",
            "<databaseChangeLog><createIndex><column name=\"tenant_code\"/></createIndex></databaseChangeLog>",
        ),
    ];
    let findings = check_liquibase(
        &files,
        &selected(&["bad.xml", "good.xml", "index.xml"]),
        &settings,
    );
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].path, path("bad.xml"));
    assert!(findings[0].rule.starts_with("require:column@type"));
}
