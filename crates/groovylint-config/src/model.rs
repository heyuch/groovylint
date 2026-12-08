//! The resolved configuration consumed by the analyzers.
//!
//! Both the native `groovylint.toml` format and the legacy `CodeNarc` XML
//! ruleset are parsed into this model. The analyzers never read a configuration
//! file themselves, so there is exactly one place where defaults, severities and
//! project settings are decided.

use std::fmt;
use std::path::PathBuf;

use groovylint_arch::ArchConfig;
use groovylint_core::Severity;
use groovylint_rules::{RuleEntry, RuleProperties};
use groovylint_semantics::EnumVisibility;

/// A configuration error.
#[derive(Debug)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    /// Creates an error with a human-readable message.
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

/// How nullness analysis reports findings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NullnessMode {
    /// Only definitely-null dereferences.
    Conservative,
    /// Also possible-null dereferences.
    Inferred,
    /// Inferred plus definite field-initialisation checks.
    Strict,
}

impl NullnessMode {
    /// Parses the spelling used by the configuration file.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "conservative" => Some(Self::Conservative),
            "inferred" => Some(Self::Inferred),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }

    /// Returns the configuration spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conservative => "conservative",
            Self::Inferred => "inferred",
            Self::Strict => "strict",
        }
    }
}

/// Nullness analyzer settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NullcheckSettings {
    /// Whether the analyzer runs.
    pub enabled: bool,
    /// Reporting mode.
    pub mode: NullnessMode,
    /// Optional nullness contract file.
    pub contracts: Option<PathBuf>,
    /// Only analyze classes marked with `@NullMarked`/`@NonNullApi`.
    pub marked_only: bool,
    /// Report non-null fields that constructors never initialize.
    pub initialization_check: bool,
}

impl Default for NullcheckSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: NullnessMode::Conservative,
            contracts: None,
            marked_only: false,
            initialization_check: true,
        }
    }
}

/// Settings shared by rules that look at more than one file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectSettings {
    /// Which enum declarations a file may use.
    pub enum_visibility: EnumVisibility,
}

/// The configured rules, in document order.
#[derive(Clone, Debug, Default)]
pub struct RuleSelection {
    /// One entry per configured rule.
    pub rules: Vec<RuleEntry>,
    /// Rule sets merged into this selection, relative to the configuration file.
    ///
    /// Includes are resolved by [`crate::load_any`]; entries from this file come
    /// first, so a local entry overrides an included one for the same rule.
    pub includes: Vec<PathBuf>,
}

impl RuleSelection {
    /// Adds or replaces an entry. The last mention of an id wins.
    pub fn insert(&mut self, entry: RuleEntry) {
        if let Some(existing) = self.rules.iter_mut().find(|rule| rule.id == entry.id) {
            *existing = entry;
            return;
        }
        self.rules.push(entry);
    }

    /// Adds an entry only when its id is not configured yet.
    ///
    /// Used for includes: the including file always wins.
    pub fn append(&mut self, entry: RuleEntry) {
        if self.rules.iter().any(|rule| rule.id == entry.id) {
            return;
        }
        self.rules.push(entry);
    }

    /// Returns whether no rule is configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Returns the number of configured entries, including disabled ones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Converts a `CodeNarc` ruleset into the same selection model.
    #[must_use]
    pub fn from_codenarc(ruleset: &crate::codenarc::Ruleset) -> Self {
        let mut selection = Self::default();
        for rule in &ruleset.rules {
            let mut entry = RuleEntry::new(rule.class_name.clone());
            entry.properties = rule
                .properties
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<RuleProperties>();
            selection.insert(entry);
        }
        selection
    }
}

/// A configuration with every section resolved.
#[derive(Clone, Debug, Default)]
pub struct ResolvedConfig {
    /// Lint rule selection.
    pub rules: RuleSelection,
    /// Project-wide rule settings.
    pub project: ProjectSettings,
    /// Architecture rules, when the configuration declares them.
    pub architecture: Option<ArchConfig>,
    /// Nullness analyzer settings.
    pub nullcheck: NullcheckSettings,
    /// Liquibase changelog policy, when configured.
    pub liquibase: Option<groovylint_resources::LiquibaseSettings>,
    /// `MyBatis` mapper XML policy, when configured.
    pub mybatis: Option<groovylint_resources::MybatisSettings>,
    /// Baseline file, when the configuration names one.
    pub baseline: Option<PathBuf>,
    /// Lowest severity that fails the run; `None` fails on any finding.
    pub fail_on: Option<Severity>,
    /// Constructs that were accepted but not interpreted.
    pub warnings: Vec<String>,
}

impl ResolvedConfig {
    /// Returns whether any analyzer is enabled.
    #[must_use]
    pub fn has_analyzer(&self) -> bool {
        !self.rules.rules.iter().all(|rule| !rule.enabled)
            || self.architecture.is_some()
            || self.liquibase.is_some()
            || self.mybatis.is_some()
            || self.nullcheck.enabled
    }
}

/// Parses a severity override.
pub(crate) fn parse_severity(value: &str) -> Option<Severity> {
    match value.trim().to_ascii_lowercase().as_str() {
        "info" => Some(Severity::Info),
        "warning" | "warn" => Some(Severity::Warning),
        "error" => Some(Severity::Error),
        _ => None,
    }
}

/// Returns whether a severity spelling disables the rule.
pub(crate) fn is_disabled_severity(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "off" | "none" | "disabled"
    )
}
