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
use groovylint_syntax::xml::{self, XmlComment, XmlDocument, XmlElement, XmlNode};

/// Settings for the Liquibase rule family.
#[derive(Clone, Debug, Default)]
pub struct LiquibaseSettings {
    /// Change shapes that must not appear.
    pub forbid: Vec<ForbidPattern>,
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
        if element.is("include") {
            self.collect_include(file, element);
        } else if element.is("includeAll") {
            self.collect_include_all(file, element);
        }
        self.track_tables(file, element);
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
