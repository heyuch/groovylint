//! CLI argument definitions.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::changed::ChangedArgs;

/// Static analysis for Groovy, inspired by `CodeNarc` and Checker Framework.
#[derive(Debug, Parser)]
#[command(name = "groovylint", version, about, long_about = None)]
pub struct Cli {
    /// Command to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Top-level commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run all selected analyzers over one discovery/read/parse pipeline.
    Analyze(AnalyzeArgs),
    /// Analyze Groovy source files with `CodeNarc` rules.
    Check(CheckArgs),
    /// Build the project-wide declaration index once, for reuse by rule runs.
    Index(IndexArgs),
    /// Run annotation-free nullness analysis.
    Nullcheck(NullcheckArgs),
    /// Run project architecture rules.
    Arch(ArchArgs),
    /// Manage the debt baseline.
    Baseline(BaselineArgs),
}

/// Arguments for `groovylint analyze`.
#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct AnalyzeArgs {
    /// Files or directories to analyze.
    #[arg(value_name = "PATH", default_value = ".")]
    pub paths: Vec<PathBuf>,

    /// Unified configuration (`groovylint.toml`). Sections for rules,
    /// architecture and nullness select the analyzers; an XML ruleset is still
    /// accepted and imported.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// `CodeNarc` XML ruleset or native configuration. Omit to disable lint rules.
    #[arg(long, value_name = "FILE")]
    pub rules: Option<PathBuf>,

    /// Architecture TOML configuration. Omit to disable architecture rules.
    #[arg(long, value_name = "FILE")]
    pub arch_config: Option<PathBuf>,

    /// Enable annotation-free nullness analysis.
    #[arg(long)]
    pub nullcheck: bool,

    /// Nullness reporting mode.
    #[arg(long, value_enum, default_value_t = NullnessModeArg::Conservative)]
    pub nullcheck_mode: NullnessModeArg,

    /// Optional TOML contract file for nullness models.
    #[arg(long, value_name = "FILE")]
    pub contracts: Option<PathBuf>,

    /// Only analyze classes or packages marked with `@NullMarked`/`@NonNullApi`.
    #[arg(long)]
    pub marked_only: bool,

    /// Report non-null fields that constructors never initialize.
    #[arg(long, value_name = "BOOL", default_value_t = true, action = clap::ArgAction::Set)]
    pub initialization_check: bool,

    /// Skip every path containing this substring. Repeatable.
    #[arg(long, value_name = "SUBSTRING")]
    pub exclude: Vec<String>,

    /// Diagnostic output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Lowest severity that fails the run. Defaults to any finding.
    #[arg(long, value_enum, value_name = "SEVERITY")]
    pub fail_on: Option<FailOnArg>,

    /// Number of worker threads. Defaults to available parallelism.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,

    /// Debt baseline file.
    #[arg(long, value_name = "FILE")]
    pub baseline: Option<PathBuf>,

    /// Also print findings accepted by the baseline.
    #[arg(long)]
    pub show_baselined: bool,

    /// Persistent symbol cache directory for architecture analysis.
    #[arg(long, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,

    /// XML resources to check (files or directories), for resource rules such
    /// as Liquibase. Every changelog under the project is still read for context.
    #[arg(long, value_name = "PATH")]
    pub resource: Vec<PathBuf>,

    /// Reuse a project index written by `groovylint index` instead of building
    /// one for this run.
    #[arg(long, value_name = "FILE")]
    pub project_index: Option<PathBuf>,

    /// Project root used for module ids and the project-wide index. Defaults to
    /// the common parent of the analyzed paths.
    #[arg(long, value_name = "DIR")]
    pub project_root: Option<PathBuf>,

    /// Restrict the analysis to files the branch changed.
    #[command(flatten)]
    pub changed: ChangedArgs,
}

/// Arguments for `groovylint check`.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Files or directories to analyze.
    #[arg(value_name = "PATH", default_value = ".")]
    pub paths: Vec<PathBuf>,

    /// Unified configuration (`groovylint.toml`) or a `CodeNarc` XML ruleset.
    /// Defaults to the vendored `CodeNarc` basic ruleset.
    #[arg(short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Skip every path containing this substring. Repeatable.
    ///
    /// Use it to mirror a main-only `CodeNarc` setup: `--exclude /src/test/`.
    #[arg(long, value_name = "SUBSTRING")]
    pub exclude: Vec<String>,

    /// Diagnostic output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Lowest severity that fails the run. Defaults to any finding.
    #[arg(long, value_enum, value_name = "SEVERITY")]
    pub fail_on: Option<FailOnArg>,

    /// Number of worker threads. Defaults to available parallelism.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,

    /// Debt baseline file.
    #[arg(long, value_name = "FILE")]
    pub baseline: Option<PathBuf>,

    /// Also print findings accepted by the baseline.
    #[arg(long)]
    pub show_baselined: bool,

    /// Persistent symbol cache directory for architecture analysis.
    #[arg(long, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,

    /// XML resources to check (files or directories), for resource rules such
    /// as Liquibase. Every changelog under the project is still read for context.
    #[arg(long, value_name = "PATH")]
    pub resource: Vec<PathBuf>,

    /// Reuse a project index written by `groovylint index` instead of building
    /// one for this run.
    #[arg(long, value_name = "FILE")]
    pub project_index: Option<PathBuf>,

    /// Project root used for module ids and the project-wide index. Defaults to
    /// the common parent of the analyzed paths.
    #[arg(long, value_name = "DIR")]
    pub project_root: Option<PathBuf>,

    /// Restrict the analysis to files the branch changed.
    #[command(flatten)]
    pub changed: ChangedArgs,
}

/// Arguments for `groovylint arch`.
#[derive(Debug, Args)]
pub struct ArchArgs {
    /// Files or directories to analyze.
    #[arg(value_name = "PATH", default_value = ".")]
    pub paths: Vec<PathBuf>,

    /// Architecture TOML configuration, or a `groovylint.toml` whose
    /// `[architecture]` section is used.
    #[arg(short, long, value_name = "FILE")]
    pub config: PathBuf,

    /// Skip every path containing this substring. Repeatable.
    #[arg(long, value_name = "SUBSTRING")]
    pub exclude: Vec<String>,

    /// Diagnostic output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Lowest severity that fails the run. Defaults to any finding.
    #[arg(long, value_enum, value_name = "SEVERITY")]
    pub fail_on: Option<FailOnArg>,

    /// Number of worker threads. Defaults to available parallelism.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,

    /// Debt baseline file.
    #[arg(long, value_name = "FILE")]
    pub baseline: Option<PathBuf>,

    /// Also print findings accepted by the baseline.
    #[arg(long)]
    pub show_baselined: bool,

    /// Persistent symbol cache directory for architecture analysis.
    #[arg(long, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,

    /// Project root used for module ids and the project-wide index. Defaults to
    /// the common parent of the analyzed paths.
    #[arg(long, value_name = "DIR")]
    pub project_root: Option<PathBuf>,

    /// Restrict the analysis to files the branch changed.
    #[command(flatten)]
    pub changed: ChangedArgs,
}

/// Arguments for `groovylint index`.
#[derive(Debug, Args)]
pub struct IndexArgs {
    /// Files or directories to index.
    #[arg(value_name = "PATH", default_value = ".")]
    pub paths: Vec<PathBuf>,

    /// Project root used for module ids. Defaults to the first path.
    #[arg(long, value_name = "DIR")]
    pub project_root: Option<PathBuf>,

    /// Where to write the index file.
    #[arg(long, value_name = "FILE")]
    pub output: PathBuf,

    /// Skip every path containing this substring. Repeatable.
    #[arg(long, value_name = "SUBSTRING")]
    pub exclude: Vec<String>,

    /// Number of worker threads. Defaults to available parallelism.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,
}

/// Arguments for `groovylint nullcheck`.
#[derive(Debug, Args)]
pub struct NullcheckArgs {
    /// Files or directories to analyze.
    #[arg(value_name = "PATH", default_value = ".")]
    pub paths: Vec<PathBuf>,

    /// Nullness reporting mode.
    #[arg(long, value_enum, default_value_t = NullnessModeArg::Conservative)]
    pub mode: NullnessModeArg,

    /// Diagnostic output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Skip every path containing this substring. Repeatable.
    #[arg(long, value_name = "SUBSTRING")]
    pub exclude: Vec<String>,

    /// Optional TOML contract file for project/library models.
    #[arg(long, value_name = "FILE")]
    pub contracts: Option<PathBuf>,

    /// Project root used for module ids. Defaults to the common parent of the
    /// analyzed paths.
    #[arg(long, value_name = "DIR")]
    pub project_root: Option<PathBuf>,

    /// Only analyze classes or packages marked with `@NullMarked`/`@NonNullApi`.
    #[arg(long)]
    pub marked_only: bool,

    /// Report non-null fields that constructors never initialize.
    ///
    /// Turn this off for frameworks that inject fields (`Spring`, `MyBatis`).
    #[arg(
        long,
        value_name = "BOOL",
        default_value_t = true,
        action = clap::ArgAction::Set
    )]
    pub initialization_check: bool,

    /// Lowest severity that fails the run. Defaults to any finding.
    #[arg(long, value_enum, value_name = "SEVERITY")]
    pub fail_on: Option<FailOnArg>,

    /// Number of worker threads. Defaults to available parallelism.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,

    /// Debt baseline file.
    #[arg(long, value_name = "FILE")]
    pub baseline: Option<PathBuf>,

    /// Also print findings accepted by the baseline.
    #[arg(long)]
    pub show_baselined: bool,

    /// Persistent symbol cache directory for architecture analysis.
    #[arg(long, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,

    /// Restrict the analysis to files the branch changed.
    #[command(flatten)]
    pub changed: ChangedArgs,
}

/// Lowest severity that makes a run fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FailOnArg {
    /// Fail on any finding.
    Info,
    /// Fail on warnings and errors.
    Warning,
    /// Fail only on errors.
    Error,
}

/// Nullness analysis modes exposed by the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NullnessModeArg {
    /// Report only definitely-null dereferences.
    Conservative,
    /// Also report possible-null dereferences.
    Inferred,
    /// Inferred plus definite field-initialisation checks.
    Strict,
}

/// Arguments for `groovylint baseline`.
#[derive(Debug, Args)]
pub struct BaselineArgs {
    #[command(subcommand)]
    pub command: BaselineCommand,
}

/// Baseline management actions.
#[derive(Debug, Subcommand)]
pub enum BaselineCommand {
    /// Create a baseline from the current findings. Fails if the file exists.
    Init(BaselineInitArgs),
    /// Remove stale entries and lower counts. Never adds a fingerprint.
    Update(BaselineUpdateArgs),
    /// Reject added fingerprints or increased counts relative to a git ref.
    Verify(BaselineVerifyArgs),
}

/// Arguments for `groovylint baseline init`.
#[derive(Debug, Args)]
pub struct BaselineInitArgs {
    /// Baseline file to create.
    #[arg(long, value_name = "FILE")]
    pub file: PathBuf,
    #[command(flatten)]
    pub analysis: AnalyzeArgs,
}

/// Arguments for `groovylint baseline update`.
#[derive(Debug, Args)]
pub struct BaselineUpdateArgs {
    /// Baseline file to update.
    #[arg(long, value_name = "FILE")]
    pub file: PathBuf,
    #[command(flatten)]
    pub analysis: AnalyzeArgs,
}

/// Arguments for `groovylint baseline verify`.
#[derive(Debug, Args)]
pub struct BaselineVerifyArgs {
    /// Baseline file to verify.
    #[arg(long, value_name = "FILE")]
    pub file: PathBuf,
    /// Git ref holding the accepted baseline, for example `origin/main`.
    #[arg(long, value_name = "REF")]
    pub against: String,
}

/// Supported diagnostic output formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable text.
    Text,
    /// Machine-readable JSON.
    Json,
}
