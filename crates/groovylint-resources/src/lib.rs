//! Policy checks over XML resources.
//!
//! The first rule family is Liquibase changelogs: forbidden change shapes,
//! include-chain coverage and "one table lives in one changelog". Like the
//! enum/`@I18nText` index, a changed-files run still reads every changelog for
//! context and reports only on the selected files, so a cross-file conclusion is
//! never based on half of the project.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use groovylint_core::Severity;
use groovylint_syntax::xml::{self, XmlComment, XmlDocument, XmlElement, XmlNode, XmlText};

/// Settings for the Liquibase rule family.
#[derive(Clone, Debug, Default)]
pub struct LiquibaseSettings {
    /// Change shapes that must not appear.
    pub forbid: Vec<ForbidPattern>,
    /// Shapes that must carry an attribute with a given value.
    pub require: Vec<RequirePattern>,
    /// Whether `<rollback>` sections are checked too.
    pub include_rollback: bool,
    /// Severity of every finding.
    pub severity: Option<Severity>,
}

/// One forbidden XML shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForbidPattern {
    /// Element local name.
    pub element: String,
    /// Required attribute.
    pub attribute: Option<String>,
    /// Glob the attribute value must match, when `attribute` is set.
    pub value: Option<String>,
    /// Required direct parent element.
    pub under: Option<String>,
    /// Explanation appended to the finding.
    pub note: Option<String>,
}

impl ForbidPattern {
    /// Stable category used as the diagnostic rule name.
    #[must_use]
    pub fn id(&self) -> String {
        let mut id = self.element.clone();
        if let Some(attribute) = &self.attribute {
            id.push('@');
            id.push_str(attribute);
        }
        if let Some(under) = &self.under {
            id.push('<');
            id.push_str(under);
        }
        id
    }

    /// Human-readable explanation of a hit.
    #[must_use]
    pub fn describe(&self) -> String {
        let mut text = format!("禁止出现 <{}>", self.element);
        if let Some(attribute) = &self.attribute {
            let _ = write!(text, " 的 {attribute}");
            if let Some(value) = &self.value {
                let _ = write!(text, "=\"{value}\"");
            }
            text.push_str(" 属性");
        }
        if let Some(under) = &self.under {
            let _ = write!(text, "（在 <{under}> 内）");
        }
        if let Some(note) = &self.note {
            let _ = write!(text, "：{note}");
        }
        text
    }

    fn matches(&self, element: &XmlElement, parent: Option<&XmlElement>) -> bool {
        if element.name != self.element {
            return false;
        }
        if let Some(under) = &self.under
            && parent.is_none_or(|parent| parent.name != *under)
        {
            return false;
        }
        let Some(attribute) = &self.attribute else {
            return true;
        };
        let Some(value) = element.attribute(attribute) else {
            return false;
        };
        self.value
            .as_ref()
            .is_none_or(|pattern| glob_matches(pattern, value))
    }
}

/// One "elements matching a selector must carry an attribute value" rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequirePattern {
    /// Element local name.
    pub element: String,
    /// Attribute that selects the element, when set.
    pub attribute: Option<String>,
    /// Glob the selecting attribute must match, when set.
    pub value: Option<String>,
    /// Required direct parent element, when set.
    pub under: Option<String>,
    /// Attribute that must be present with the required value.
    pub required_attribute: String,
    /// Required value (glob).
    pub required_value: String,
    /// Compare the required value case-insensitively (SQL type spellings).
    pub case_insensitive: bool,
}

impl RequirePattern {
    /// Stable category used as the diagnostic rule name.
    #[must_use]
    pub fn id(&self) -> String {
        format!("require:{}@{}", self.element, self.required_attribute)
    }
}

/// Settings for the `MyBatis` mapper XML checks.
#[derive(Clone, Debug, Default)]
pub struct MybatisSettings {
    /// Statement elements that must not appear, for example `delete`.
    pub forbid: Vec<String>,
    /// Whether quoted SQL literals are reported.
    pub sql_literals: bool,
    /// Literal contents that are allowed (glob).
    pub allow_literals: Vec<String>,
    /// Severity of every finding.
    pub severity: Option<Severity>,
}

/// Whether `path` is a `MyBatis` mapper XML.
#[must_use]
pub fn is_mapper_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("Mapper.xml"))
}

/// One resource file supplied to the check.
#[derive(Clone, Debug)]
pub struct ResourceFile {
    /// Absolute path.
    pub path: PathBuf,
    /// Path shown in messages, relative to the project root.
    pub display: String,
    /// Module the file belongs to; cross-file checks stay inside one module.
    pub module: String,
    /// File contents.
    pub text: String,
}

/// One finding, still tied to its file.
#[derive(Clone, Debug)]
pub struct ResourceFinding {
    /// File the finding belongs to.
    pub path: PathBuf,
    /// Byte offset used for the report location.
    pub start: usize,
    /// Stable category, used as the diagnostic rule name.
    pub rule: String,
    /// Message.
    pub message: String,
}

/// Scans `files` and reports only findings in `selected`.
///
/// `files` must contain every changelog of the project: the cross-file checks
/// compare a selected file with the rest of the corpus.
#[must_use]
pub fn check_liquibase(
    files: &[ResourceFile],
    selected: &BTreeSet<PathBuf>,
    settings: &LiquibaseSettings,
) -> Vec<ResourceFinding> {
    let mut scanner = LiquibaseScanner::new(settings, selected);
    for file in files {
        scanner.scan_file(file);
    }
    scanner.finish()
}

/// Scans mapper XML files and reports only findings in `selected`.
#[must_use]
pub fn check_mybatis(
    files: &[ResourceFile],
    selected: &BTreeSet<PathBuf>,
    settings: &MybatisSettings,
) -> Vec<ResourceFinding> {
    let mut findings = Vec::new();
    for file in files {
        let is_selected = selected.contains(&file.path);
        let Ok(document) = xml::parse(&file.text) else {
            continue;
        };
        let mut statement: Option<usize> = None;
        for node in &document.nodes {
            match node {
                XmlNode::Element(element) => {
                    if let Some(depth) = statement
                        && element.depth <= depth
                    {
                        statement = None;
                    }
                    if is_selected && settings.forbid.iter().any(|name| name == &element.name) {
                        findings.push(ResourceFinding {
                            path: file.path.clone(),
                            start: element.start,
                            rule: format!("mybatis.{}", element.name),
                            message: format!(
                                "MyBatis mapper 不允许出现 <{}>：删除一律逻辑删除，通过 update 实现",
                                element.name
                            ),
                        });
                    }
                    if is_statement(&element.name) {
                        statement = Some(element.depth);
                    }
                }
                XmlNode::Text(text) => {
                    if !is_selected || !settings.sql_literals {
                        continue;
                    }
                    let Some(depth) = statement else {
                        continue;
                    };
                    if text.depth <= depth {
                        continue;
                    }
                    collect_literals(&file.path, text, settings, &mut findings);
                }
                XmlNode::Comment(_) => {}
            }
        }
    }
    findings.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.start.cmp(&right.start))
    });
    findings
}

fn is_statement(name: &str) -> bool {
    matches!(name, "select" | "update" | "insert" | "delete" | "sql")
}

fn collect_literals(
    path: &Path,
    text: &XmlText,
    settings: &MybatisSettings,
    findings: &mut Vec<ResourceFinding>,
) {
    let mut rest = text.text.as_str();
    let mut consumed = 0;
    while let Some(start) = rest.find('\'') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('\'') else {
            break;
        };
        let literal = &after[..end];
        let offset = text.start + consumed + start;
        consumed += start + 1 + end + 1;
        rest = &after[end + 1..];
        if literal.is_empty()
            || settings
                .allow_literals
                .iter()
                .any(|allowed| glob_matches(allowed, literal))
        {
            continue;
        }
        findings.push(ResourceFinding {
            path: path.to_path_buf(),
            start: offset,
            rule: "sql-literal".to_string(),
            message: format!(
                "SQL 里出现字面量 '{literal}'：应改为 #{{}} 参数传递，或把允许的值加入 allow_literals"
            ),
        });
    }
}

/// Whether `path` is a changelog the context scan should read.
#[must_use]
pub fn is_changelog_path(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    text.contains("/db-scripts/")
        && Path::new(&text)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
}

/// Key relative to `db-scripts/`: `db-ddl/address.xml`.
#[must_use]
pub fn key_of(path: &Path) -> Option<String> {
    let text = path.to_string_lossy().replace('\\', "/");
    let at = text.find("/db-scripts/")?;
    Some(text[at + "/db-scripts/".len()..].to_string())
}

struct LiquibaseScanner<'a> {
    settings: &'a LiquibaseSettings,
    selected: &'a BTreeSet<PathBuf>,
    findings: Vec<ResourceFinding>,
    /// (module, table) -> (file -> first span).
    tables: BTreeMap<(String, String), BTreeMap<PathBuf, usize>>,
    included: BTreeMap<String, BTreeSet<String>>,
    include_all: BTreeMap<String, Vec<String>>,
    schema_roots: BTreeMap<String, BTreeSet<String>>,
    keys: BTreeMap<PathBuf, String>,
    displays: BTreeMap<PathBuf, String>,
    modules: BTreeMap<PathBuf, String>,
}

impl<'a> LiquibaseScanner<'a> {
    fn new(settings: &'a LiquibaseSettings, selected: &'a BTreeSet<PathBuf>) -> Self {
        Self {
            settings,
            selected,
            findings: Vec::new(),
            tables: BTreeMap::new(),
            included: BTreeMap::new(),
            include_all: BTreeMap::new(),
            schema_roots: BTreeMap::new(),
            keys: BTreeMap::new(),
            displays: BTreeMap::new(),
            modules: BTreeMap::new(),
        }
    }

    fn scan_file(&mut self, file: &ResourceFile) {
        self.displays
            .insert(file.path.clone(), file.display.clone());
        self.modules.insert(file.path.clone(), file.module.clone());
        let key = key_of(&file.path);
        if let Some(key) = &key {
            self.keys.insert(file.path.clone(), key.clone());
            if is_schema_root(key) {
                self.schema_roots
                    .entry(file.module.clone())
                    .or_default()
                    .insert(key.clone());
            }
        }
        let Ok(document) = xml::parse(&file.text) else {
            return;
        };
        let selected = self.selected.contains(&file.path);
        let mut state = FileState::new();
        for node in &document.nodes {
            match node {
                XmlNode::Comment(comment) => {
                    self.comment(file, selected, comment, &mut state);
                }
                XmlNode::Element(element) => {
                    self.element(file, selected, element, &document, &mut state);
                }
                XmlNode::Text(_) => {}
            }
        }
    }

    fn comment(
        &mut self,
        file: &ResourceFile,
        selected: bool,
        comment: &XmlComment,
        state: &mut FileState,
    ) {
        const SUPPRESS: &str = "static-checks-disable-next";
        const REASON: &str = "reason:";
        let text = comment.text.trim();
        let Some(rest) = text.strip_prefix(SUPPRESS) else {
            return;
        };
        let rest = rest.trim();
        let reason_at = rest.find(REASON);
        let ids = reason_at.map_or(rest, |at| &rest[..at]).trim();
        let reason = reason_at.map_or("", |at| &rest[at + REASON.len()..]).trim();
        if ids.is_empty() || reason.is_empty() {
            if selected {
                self.findings.push(ResourceFinding {
                    path: file.path.clone(),
                    start: comment.start,
                    rule: "suppression-without-reason".to_string(),
                    message: format!(
                        "抑制指令写成 `<!-- {SUPPRESS} <pattern|*> reason: 为什么 -->`，缺 reason 时不生效"
                    ),
                });
            }
            return;
        }
        let parsed: Vec<String> = ids
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect();
        state.suppressed = Some((parsed, None));
    }

    fn element(
        &mut self,
        file: &ResourceFile,
        selected: bool,
        element: &XmlElement,
        document: &XmlDocument,
        state: &mut FileState,
    ) {
        let depth = element.depth;

        if let Some(rollback) = state.rollback_depth
            && depth <= rollback
        {
            state.rollback_depth = None;
        }
        if let Some((_, Some(suppressed_depth))) = &state.suppressed
            && depth <= *suppressed_depth
        {
            state.suppressed = None;
        }
        if let Some((_, change_set_depth)) = &state.change_set
            && depth <= *change_set_depth
        {
            state.change_set = None;
        }

        if element.is("changeSet") {
            let id = element.attribute("id").unwrap_or_default().to_string();
            state.change_set = Some((id, depth));
        }

        if element.is("rollback") && !self.settings.include_rollback {
            if state.rollback_depth.is_none() {
                state.rollback_depth = Some(depth);
            }
            return;
        }
        if state.rollback_depth.is_some() {
            return;
        }

        if let Some((ids, None)) = &state.suppressed {
            state.suppressed = Some((ids.clone(), Some(depth)));
        }

        self.match_patterns(file, selected, element, document, state);
        self.match_requirements(file, selected, element, document, state);
        if element.is("include") {
            self.collect_include(file, element);
        } else if element.is("includeAll") {
            self.collect_include_all(file, element);
        }
        self.track_tables(file, element);
    }

    fn match_requirements(
        &mut self,
        file: &ResourceFile,
        selected: bool,
        element: &XmlElement,
        document: &XmlDocument,
        state: &FileState,
    ) {
        let parent = element.parent.and_then(|index| document.element(index));
        for pattern in self.settings.require.clone() {
            if element.name != pattern.element {
                continue;
            }
            if let Some(under) = &pattern.under
                && parent.is_none_or(|parent| parent.name != *under)
            {
                continue;
            }
            if let Some(attribute) = &pattern.attribute {
                let Some(value) = element.attribute(attribute) else {
                    continue;
                };
                if pattern
                    .value
                    .as_ref()
                    .is_some_and(|expected| !glob_matches(expected, value))
                {
                    continue;
                }
            }
            let actual = element.attribute(&pattern.required_attribute);
            let satisfied = actual.is_some_and(|value| {
                if pattern.case_insensitive {
                    glob_matches(
                        &pattern.required_value.to_ascii_lowercase(),
                        &value.to_ascii_lowercase(),
                    )
                } else {
                    glob_matches(&pattern.required_value, value)
                }
            });
            if satisfied || !selected || state.is_suppressed(&pattern.id(), element.depth) {
                continue;
            }
            self.findings.push(ResourceFinding {
                path: file.path.clone(),
                start: element.start,
                rule: pattern.id(),
                message: format!(
                    "<{}> 必须带有 {}={}（当前为 {}）",
                    element.name,
                    pattern.required_attribute,
                    pattern.required_value,
                    actual.map_or("缺失", |value| value)
                ),
            });
        }
    }

    fn match_patterns(
        &mut self,
        file: &ResourceFile,
        selected: bool,
        element: &XmlElement,
        document: &XmlDocument,
        state: &FileState,
    ) {
        let parent = element.parent.and_then(|index| document.element(index));
        let change_set = state.change_set.as_ref().map(|(id, _)| id.as_str());
        for pattern in &self.settings.forbid {
            if !pattern.matches(element, parent) {
                continue;
            }
            if state.is_suppressed(&pattern.id(), element.depth) || !selected {
                continue;
            }
            let mut message = pattern.describe();
            if let Some(id) = change_set {
                let _ = write!(message, "（changeSet {id}）");
            }
            self.findings.push(ResourceFinding {
                path: file.path.clone(),
                start: element.start,
                rule: pattern.id(),
                message,
            });
        }
    }

    fn collect_include(&mut self, file: &ResourceFile, element: &XmlElement) {
        let Some(key) = self.keys.get(&file.path).cloned() else {
            return;
        };
        let Some(raw) = element.attribute("file") else {
            return;
        };
        let relative = element.attribute("relativeToChangelogFile") == Some("true");
        let included = normalize_ref(raw, &key, relative);
        self.included
            .entry(file.module.clone())
            .or_default()
            .insert(included);
    }

    fn collect_include_all(&mut self, file: &ResourceFile, element: &XmlElement) {
        let Some(key) = self.keys.get(&file.path).cloned() else {
            return;
        };
        let Some(raw) = element.attribute("path") else {
            return;
        };
        let prefix = normalize_ref(raw, &key, false);
        self.include_all
            .entry(file.module.clone())
            .or_default()
            .push(prefix);
    }

    fn track_tables(&mut self, file: &ResourceFile, element: &XmlElement) {
        for attribute in ["tableName", "baseTableName", "newTableName"] {
            let Some(table) = element.attribute(attribute) else {
                continue;
            };
            if table.is_empty() {
                continue;
            }
            self.tables
                .entry((file.module.clone(), table.to_string()))
                .or_default()
                .entry(file.path.clone())
                .or_insert(element.start);
        }
    }

    fn finish(mut self) -> Vec<ResourceFinding> {
        self.report_tables();
        self.report_orphans();
        self.findings.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.start.cmp(&right.start))
        });
        self.findings
    }

    fn report_tables(&mut self) {
        let selected = self.selected.clone();
        let displays = self.displays.clone();
        let rows: Vec<(String, BTreeMap<PathBuf, usize>)> = self
            .tables
            .iter()
            .map(|((_, table), files)| (table.clone(), files.clone()))
            .collect();
        for (table, files) in &rows {
            if files.len() < 2 {
                continue;
            }
            let mut others: Vec<&str> = files
                .keys()
                .filter_map(|path| displays.get(path).map(String::as_str))
                .collect();
            others.sort_unstable();
            for (path, start) in files {
                if !selected.contains(path) {
                    continue;
                }
                let own = displays.get(path).map(String::as_str);
                let rest: Vec<&str> = others
                    .iter()
                    .copied()
                    .filter(|other| Some(*other) != own)
                    .collect();
                if rest.is_empty() {
                    continue;
                }
                self.findings.push(ResourceFinding {
                    path: path.clone(),
                    start: *start,
                    rule: "table-in-multiple-files".to_string(),
                    message: format!(
                        "表 {table} 的变更同时出现在 {}：同一张表的 DDL 请写进同一个 changelog，否则执行顺序取决于文件加载顺序",
                        rest.join("、")
                    ),
                });
            }
        }
    }

    fn report_orphans(&mut self) {
        let selected = self.selected.clone();
        let keys = self.keys.clone();
        let modules = self.modules.clone();
        for path in &selected {
            let Some(key) = keys.get(path) else {
                continue;
            };
            let Some(module) = modules.get(path) else {
                continue;
            };
            if self.schema_roots.get(module).is_none_or(BTreeSet::is_empty) {
                continue;
            }
            if is_schema_root(key) || self.is_included(module, key) {
                continue;
            }
            let hint = self.schema_hint(module);
            self.findings.push(ResourceFinding {
                path: path.clone(),
                start: 0,
                rule: "not-included".to_string(),
                message: format!(
                    "这个 changelog 没有被任何 include 指向：请把它加进 {hint}，否则不会被执行（路径 key={key}）"
                ),
            });
        }
    }

    fn is_included(&self, module: &str, key: &str) -> bool {
        if self
            .included
            .get(module)
            .is_some_and(|included| included.contains(key))
        {
            return true;
        }
        self.include_all.get(module).is_some_and(|prefixes| {
            prefixes.iter().any(|prefix| {
                key.starts_with(prefix.as_str()) && key.as_bytes().get(prefix.len()) == Some(&b'/')
            })
        })
    }

    fn schema_hint(&self, module: &str) -> String {
        match self
            .schema_roots
            .get(module)
            .and_then(|roots| roots.iter().next())
        {
            Some(key) => format!("本模块的 schema 文件（如 {key}）"),
            None => "本模块的 schema 文件（db-scripts 下 - 开头的那个）".to_string(),
        }
    }
}

/// Per-file scan state: suppression, rollback and the current changeSet.
struct FileState {
    suppressed: Option<(Vec<String>, Option<usize>)>,
    rollback_depth: Option<usize>,
    change_set: Option<(String, usize)>,
}

impl FileState {
    fn new() -> Self {
        Self {
            suppressed: None,
            rollback_depth: None,
            change_set: None,
        }
    }

    fn is_suppressed(&self, id: &str, depth: usize) -> bool {
        let Some((ids, Some(suppressed_depth))) = &self.suppressed else {
            return false;
        };
        depth >= *suppressed_depth && ids.iter().any(|entry| entry == "*" || entry == id)
    }
}

fn is_schema_root(key: &str) -> bool {
    let name = key.rsplit('/').next().unwrap_or(key);
    name.starts_with('-')
}

fn normalize_ref(raw: &str, including_key: &str, relative_to_changelog: bool) -> String {
    let mut reference = raw.trim().replace('\\', "/");
    if let Some(rest) = reference.strip_prefix("classpath:") {
        reference = rest.to_string();
    }
    while let Some(rest) = reference.strip_prefix('/') {
        reference = rest.to_string();
    }
    if let Some(rest) = reference.strip_prefix("db-scripts/") {
        reference = rest.to_string();
    }
    if relative_to_changelog {
        let slash = including_key.rfind('/');
        let directory = slash.map_or("", |at| &including_key[..=at]);
        reference = format!("{directory}{reference}");
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in reference.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            segments.pop();
            continue;
        }
        segments.push(segment);
    }
    segments.join("/")
}

/// Glob with `*` and `?`, matching the whole value.
fn glob_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let mut state = (0usize, 0usize);
    let mut backtrack: Option<(usize, usize)> = None;
    while state.1 < value.len() {
        if state.0 < pattern.len()
            && (pattern[state.0] == '?' || pattern[state.0] == value[state.1])
        {
            state = (state.0 + 1, state.1 + 1);
            continue;
        }
        if state.0 < pattern.len() && pattern[state.0] == '*' {
            backtrack = Some((state.0, state.1));
            state.0 += 1;
            continue;
        }
        let Some((star, matched)) = backtrack else {
            return false;
        };
        state = (star + 1, matched + 1);
        backtrack = Some((star, matched + 1));
    }
    while state.0 < pattern.len() && pattern[state.0] == '*' {
        state.0 += 1;
    }
    state.0 == pattern.len()
}

#[cfg(test)]
mod tests;
