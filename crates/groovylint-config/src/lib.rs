//! Configuration model for groovylint.
//!
//! Two inputs are supported and both resolve to [`ResolvedConfig`]:
//!
//! - `groovylint.toml` — the native format, covering rules, project-wide rule
//!   settings, architecture and nullness;
//! - a `CodeNarc` XML ruleset — imported into the same rule-selection model, so
//!   existing rule sets keep working without a second execution path.
//!
//! [`load`] detects the format from the content: a file whose first non-space
//! character is `<` is XML, everything else is TOML.

pub mod codenarc;
pub mod model;
pub mod native;

use std::path::{Path, PathBuf};

pub use codenarc::{CodeNarcRule, Ruleset, default_basic, default_ruleset_display_path};
pub use model::{
    ConfigError, NullcheckSettings, NullnessMode, ProjectSettings, ResolvedConfig, RuleSelection,
};

/// The detected format of a configuration file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigFormat {
    /// A `CodeNarc` XML ruleset (legacy import).
    CodenarcXml,
    /// The native `groovylint.toml` format.
    GroovylintToml,
}

/// Detects the configuration format from its content.
#[must_use]
pub fn detect_format(text: &str) -> ConfigFormat {
    if text.trim_start().starts_with('<') {
        ConfigFormat::CodenarcXml
    } else {
        ConfigFormat::GroovylintToml
    }
}

/// A configuration file's content, before a command decides what to run.
#[derive(Clone, Debug)]
pub enum Loaded {
    /// A `groovylint.toml` or a `CodeNarc` XML ruleset, already mapped to the
    /// unified model.
    Config(Box<ResolvedConfig>),
    /// A standalone `architecture.toml`, kept readable by `arch` and by
    /// `analyze --arch-config`.
    Architecture(groovylint_arch::ArchConfig),
}

/// Loads a configuration file, accepting a standalone architecture file too.
///
/// A TOML file that only carries architecture sections (`targets`, `rule`,
/// `structure`) is a legacy `architecture.toml`; anything else is either the
/// native format or an XML ruleset.
pub fn load_any(path: &Path) -> Result<Loaded, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        ConfigError::new(format!(
            "failed to read configuration `{}`: {error}",
            path.display()
        ))
    })?;
    if detect_format(&text) == ConfigFormat::CodenarcXml {
        return Ok(Loaded::Config(Box::new(codenarc_config(&text, path)?)));
    }
    let value: toml::Value = toml::from_str(&text)
        .map_err(|error| ConfigError::new(format!("{}: invalid TOML: {error}", path.display())))?;
    if is_legacy_architecture(&value) {
        let config = groovylint_arch::parse(&text)
            .map_err(|error| ConfigError::new(format!("{}: {error}", path.display())))?;
        return Ok(Loaded::Architecture(config));
    }
    let mut config = native::parse(&text, &path.display().to_string())?;
    resolve_includes(&mut config, path)?;
    resolve_relative_paths(&mut config, path);
    Ok(Loaded::Config(Box::new(config)))
}

/// Loads a configuration file in either supported format.
pub fn load(path: &Path) -> Result<ResolvedConfig, ConfigError> {
    match load_any(path)? {
        Loaded::Config(config) => Ok(*config),
        Loaded::Architecture(_) => Err(ConfigError::new(format!(
            "`{}` is a standalone architecture configuration; pass it to `arch` or `analyze --arch-config`",
            path.display()
        ))),
    }
}

/// Returns the default configuration: the vendored `CodeNarc` basic ruleset.
#[must_use]
pub fn default_basic_config() -> ResolvedConfig {
    ResolvedConfig {
        rules: RuleSelection::from_codenarc(&default_basic()),
        ..ResolvedConfig::default()
    }
}

/// Resolves paths that are written relative to the configuration file.
///
/// Contract files are configuration-specific, so they default to the
/// configuration's directory; a baseline file stays project-relative because CI
/// and the command line both address it from the working directory.
fn resolve_relative_paths(config: &mut ResolvedConfig, origin: &Path) {
    let base = origin.parent().unwrap_or_else(|| Path::new("."));
    if let Some(contracts) = &config.nullcheck.contracts
        && contracts.is_relative()
    {
        config.nullcheck.contracts = Some(base.join(contracts));
    }
}

/// Maximum include nesting; a configuration deeper than this is a mistake.
const MAX_INCLUDE_DEPTH: usize = 8;

/// Merges the rule selections named by `rules.include`.
///
/// Paths are relative to the including file. An included file may be a native
/// configuration or a `CodeNarc` XML ruleset, and may include further files.
/// Only its `[rules]` section is merged; other sections are ignored with a
/// warning. Includes never override an entry the including file defines.
fn resolve_includes(config: &mut ResolvedConfig, origin: &Path) -> Result<(), ConfigError> {
    let canonical = std::fs::canonicalize(origin).unwrap_or_else(|_| origin.to_path_buf());
    let mut stack = vec![canonical];
    resolve_includes_at(config, origin, &mut stack)
}

fn resolve_includes_at(
    config: &mut ResolvedConfig,
    origin: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<(), ConfigError> {
    if stack.len() > MAX_INCLUDE_DEPTH {
        return Err(ConfigError::new(format!(
            "{}: includes nest deeper than {MAX_INCLUDE_DEPTH} levels",
            origin.display()
        )));
    }
    let includes = std::mem::take(&mut config.rules.includes);
    let base = origin.parent().unwrap_or_else(|| Path::new("."));
    for include in includes {
        let path = base.join(&include);
        let canonical = std::fs::canonicalize(&path).map_err(|error| {
            ConfigError::new(format!(
                "{}: include `{}` cannot be read: {error}",
                origin.display(),
                path.display()
            ))
        })?;
        if stack.contains(&canonical) {
            return Err(ConfigError::new(format!(
                "{}: include cycle through `{}`",
                origin.display(),
                path.display()
            )));
        }
        let mut included = load_rule_selection(&canonical)?;
        stack.push(canonical.clone());
        let nested = resolve_includes_at(&mut included, &canonical, stack);
        stack.pop();
        nested?;
        config.warnings.append(&mut included.warnings);
        for rule in included.rules.rules {
            config.rules.append(rule);
        }
    }
    Ok(())
}

/// Loads only the rule selection of a configuration file.
fn load_rule_selection(path: &Path) -> Result<ResolvedConfig, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        ConfigError::new(format!(
            "failed to read included configuration `{}`: {error}",
            path.display()
        ))
    })?;
    if detect_format(&text) == ConfigFormat::CodenarcXml {
        return codenarc_config(&text, path);
    }
    let mut config = native::parse(&text, &path.display().to_string())?;
    if config.architecture.is_some()
        || config.nullcheck.enabled
        || config.baseline.is_some()
        || !config.project.enum_visibility.is_empty()
    {
        config.warnings.push(format!(
            "{}: only the [rules] section of an include is merged; its other sections were ignored",
            path.display()
        ));
    }
    Ok(config)
}

fn codenarc_config(text: &str, path: &Path) -> Result<ResolvedConfig, ConfigError> {
    let ruleset = codenarc::parse(text)
        .map_err(|error| ConfigError::new(format!("{}: {error}", path.display())))?;
    Ok(ResolvedConfig {
        warnings: ruleset.warnings.clone(),
        rules: RuleSelection::from_codenarc(&ruleset),
        ..ResolvedConfig::default()
    })
}

/// Whether a parsed TOML document is a standalone architecture configuration.
fn is_legacy_architecture(value: &toml::Value) -> bool {
    let Some(table) = value.as_table() else {
        return false;
    };
    let native = ["rules", "architecture", "nullcheck", "baseline"]
        .iter()
        .any(|key| table.contains_key(*key));
    if native {
        return false;
    }
    ["targets", "rule", "structure"]
        .iter()
        .any(|key| table.contains_key(*key))
}
