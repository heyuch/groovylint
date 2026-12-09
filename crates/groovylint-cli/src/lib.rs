//! Command-line interface for `groovylint`.

mod baseline;
mod cache;
mod changed;
mod cli;
mod discovery;
mod project_index;
mod report;
mod selective;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread::available_parallelism;

use anyhow::{Context, Result, bail};
use clap::Parser;
use groovylint_config as config;
use groovylint_core::{Diagnostic, Severity, SourceFile};
use groovylint_rules::{Engine, RuleRegistry};
use groovylint_semantics::{EnumVisibility, PathIndex, ProjectIndexNeeds};
use groovylint_syntax::parser::parse;
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;

use crate::report::{FileReport, Summary, summarize, summary_line, write_json, write_text};

#[derive(Clone, Debug)]
enum RuleSource {
    File(PathBuf),
    DefaultBasic,
}

#[derive(Clone, Debug)]
struct NullcheckRequest {
    mode: groovylint_analysis::nullability::Mode,
    contracts: Option<PathBuf>,
    marked_only: bool,
    initialization_check: bool,
}

/// Which analyzers a command runs, independent of what the configuration declares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Analyzers {
    /// Rules, architecture and nullness, as configured.
    All,
    /// Lint rules only.
    Rules,
    /// Architecture only.
    Arch,
}

struct AnalysisRequest {
    paths: Vec<PathBuf>,
    /// A project index written by `groovylint index`, reused instead of built.
    project_index: Option<PathBuf>,
    /// XML resources to report on; every changelog is still read for context.
    resources: Vec<PathBuf>,
    /// Lowest severity that fails the run; `None` means any finding.
    fail_on: Option<Severity>,
    /// Project root for module ids and the project-wide index.
    project_root: Option<PathBuf>,
    /// Unified configuration file (`groovylint.toml` or a legacy ruleset).
    config: Option<PathBuf>,
    rules: Option<RuleSource>,
    arch_config: Option<PathBuf>,
    nullcheck: Option<NullcheckRequest>,
    exclude: Vec<String>,
    format: cli::OutputFormat,
    threads: Option<usize>,
    baseline: Option<PathBuf>,
    show_baselined: bool,
    cache_dir: Option<PathBuf>,
    keep_empty_reports: bool,
    changed: changed::ChangedArgs,
    analyzers: Analyzers,
}

/// Parses command-line arguments and runs the requested command.
pub fn run() -> ExitCode {
    let cli = cli::Cli::parse();
    match try_run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

impl AnalysisRequest {
    fn from_analyze(args: &cli::AnalyzeArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            project_index: args.project_index.clone(),
            resources: args.resource.clone(),
            fail_on: args.fail_on.map(fail_on_severity),
            project_root: args.project_root.clone(),
            config: args.config.clone(),
            rules: args.rules.clone().map(RuleSource::File),
            arch_config: args.arch_config.clone(),
            nullcheck: args.nullcheck.then(|| NullcheckRequest {
                mode: match args.nullcheck_mode {
                    cli::NullnessModeArg::Conservative => {
                        groovylint_analysis::nullability::Mode::Conservative
                    }
                    cli::NullnessModeArg::Inferred => {
                        groovylint_analysis::nullability::Mode::Inferred
                    }
                    cli::NullnessModeArg::Strict => groovylint_analysis::nullability::Mode::Strict,
                },
                contracts: args.contracts.clone(),
                marked_only: args.marked_only,
                initialization_check: args.initialization_check,
            }),
            exclude: args.exclude.clone(),
            format: args.format,
            threads: args.threads,
            baseline: args.baseline.clone(),
            show_baselined: args.show_baselined,
            cache_dir: args.cache_dir.clone(),
            keep_empty_reports: true,
            changed: args.changed.clone(),
            analyzers: Analyzers::All,
        }
    }

    fn from_check(args: &cli::CheckArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            project_index: args.project_index.clone(),
            resources: args.resource.clone(),
            fail_on: args.fail_on.map(fail_on_severity),
            project_root: args.project_root.clone(),
            config: args.config.clone(),
            rules: args.config.is_none().then_some(RuleSource::DefaultBasic),
            arch_config: None,
            nullcheck: None,
            exclude: args.exclude.clone(),
            format: args.format,
            threads: args.threads,
            baseline: args.baseline.clone(),
            show_baselined: args.show_baselined,
            cache_dir: args.cache_dir.clone(),
            keep_empty_reports: true,
            changed: args.changed.clone(),
            analyzers: Analyzers::Rules,
        }
    }

    fn from_arch(args: &cli::ArchArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            project_index: None,
            resources: Vec::new(),
            fail_on: args.fail_on.map(fail_on_severity),
            project_root: args.project_root.clone(),
            config: Some(args.config.clone()),
            rules: None,
            arch_config: None,
            nullcheck: None,
            exclude: args.exclude.clone(),
            format: args.format,
            threads: args.threads,
            baseline: args.baseline.clone(),
            show_baselined: args.show_baselined,
            cache_dir: args.cache_dir.clone(),
            keep_empty_reports: false,
            changed: args.changed.clone(),
            analyzers: Analyzers::Arch,
        }
    }

    fn from_nullcheck(args: &cli::NullcheckArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            project_index: None,
            resources: Vec::new(),
            fail_on: args.fail_on.map(fail_on_severity),
            project_root: args.project_root.clone(),
            config: None,
            rules: None,
            arch_config: None,
            nullcheck: Some(NullcheckRequest {
                mode: match args.mode {
                    cli::NullnessModeArg::Conservative => {
                        groovylint_analysis::nullability::Mode::Conservative
                    }
                    cli::NullnessModeArg::Inferred => {
                        groovylint_analysis::nullability::Mode::Inferred
                    }
                    cli::NullnessModeArg::Strict => groovylint_analysis::nullability::Mode::Strict,
                },
                contracts: args.contracts.clone(),
                marked_only: args.marked_only,
                initialization_check: args.initialization_check,
            }),
            exclude: args.exclude.clone(),
            format: args.format,
            threads: args.threads,
            baseline: args.baseline.clone(),
            show_baselined: args.show_baselined,
            cache_dir: args.cache_dir.clone(),
            keep_empty_reports: true,
            changed: args.changed.clone(),
            analyzers: Analyzers::All,
        }
    }
}

fn try_run(cli: cli::Cli) -> Result<ExitCode> {
    match cli.command {
        cli::Command::Analyze(args) => run_analyze(&args),
        cli::Command::Check(args) => run_check(&args),
        cli::Command::Index(args) => run_index(&args),
        cli::Command::Nullcheck(args) => run_nullcheck(&args),
        cli::Command::Arch(args) => run_arch(&args),
        cli::Command::Baseline(args) => run_baseline(&args),
    }
}

fn run_index(args: &cli::IndexArgs) -> Result<ExitCode> {
    let root = args.project_root.as_ref().map_or_else(
        || project_root(&args.paths),
        |path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
    );
    let (discovered, _) =
        select_files(&args.paths, &changed::ChangedArgs::default(), &args.exclude)?;
    if discovered.is_empty() {
        bail!("no Groovy source files found to index");
    }
    // The freshness check only needs paths and mtimes. Canonicalizing 25k paths
    // costs more than the check itself, so it happens only on a rebuild.
    let newest_source_mtime = project_index::newest_mtime(&discovered);
    if project_index::is_fresh(&args.output, newest_source_mtime) {
        eprintln!("project index: up to date ({})", args.output.display());
        return Ok(ExitCode::SUCCESS);
    }
    let files: Vec<PathBuf> = discovered
        .into_iter()
        .map(|path| fs::canonicalize(&path).unwrap_or(path))
        .collect();
    let threads = args
        .threads
        .unwrap_or_else(|| available_parallelism().map_or(1, std::num::NonZeroUsize::get));
    if threads == 0 {
        bail!("--threads must be greater than zero");
    }
    let pool = ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .context("failed to create worker thread pool")?;
    let needs = ProjectIndexNeeds::ENUMS.union(ProjectIndexNeeds::I18N);
    let indexed = project_index::build(&pool, &files, &root, needs);
    eprintln!(
        "project index: {} enum constant(s), {} i18n producer(s), {} i18n sink(s) from {} file(s)",
        indexed.index.enums.constant_count(),
        indexed.index.i18n.producer_count(),
        indexed.index.i18n.sink_count(),
        indexed.files,
    );
    project_index::write_index(&indexed.index, &args.output, newest_source_mtime)?;
    eprintln!("project index: wrote {}", args.output.display());
    Ok(ExitCode::SUCCESS)
}

fn run_analyze(args: &cli::AnalyzeArgs) -> Result<ExitCode> {
    run_request(&AnalysisRequest::from_analyze(args))
}

fn run_check(args: &cli::CheckArgs) -> Result<ExitCode> {
    run_request(&AnalysisRequest::from_check(args))
}

fn run_arch(args: &cli::ArchArgs) -> Result<ExitCode> {
    run_request(&AnalysisRequest::from_arch(args))
}

fn run_nullcheck(args: &cli::NullcheckArgs) -> Result<ExitCode> {
    run_request(&AnalysisRequest::from_nullcheck(args))
}

fn run_request(request: &AnalysisRequest) -> Result<ExitCode> {
    let analysis = collect_analysis(request)?;
    let mut reports = analysis.reports;
    let root = analysis.root;
    if !request.keep_empty_reports {
        reports.retain(|report| !report.diagnostics.is_empty());
    }

    let scope = request.changed.requested().then(|| {
        reports
            .iter()
            .map(|report| relative_path(report.source.path(), &root))
            .collect::<std::collections::BTreeSet<_>>()
    });
    let baseline = request.baseline.as_deref().or(analysis.baseline.as_deref());
    let baseline_stats = apply_baseline_option(
        &mut reports,
        &root,
        baseline,
        request.show_baselined,
        scope.as_ref(),
    )?;

    let summary = summarize(&reports);
    match request.format {
        cli::OutputFormat::Text => {
            write_text(&reports);
            eprintln!(
                "{}{}",
                summary_line(summary),
                filter_note(analysis.filter.as_ref())
            );
        }
        cli::OutputFormat::Json => print!("{}", write_json(&reports, summary)?),
    }
    if run_failed(summary, baseline_stats, analysis.fail_on) {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

/// Everything one analysis run produced.
struct Analysis {
    reports: Vec<FileReport>,
    root: PathBuf,
    filter: Option<String>,
    baseline: Option<PathBuf>,
    fail_on: Option<Severity>,
}

/// Maps the analyzer's lattice value to the architecture-facing summary.
fn arch_return_nullness(
    value: groovylint_analysis::nullability::Nullness,
) -> groovylint_arch::ReturnNullness {
    use groovylint_analysis::nullability::Nullness;
    match value {
        Nullness::NonNull => groovylint_arch::ReturnNullness::NonNull,
        Nullness::MaybeNull => groovylint_arch::ReturnNullness::MaybeNull,
        Nullness::Null => groovylint_arch::ReturnNullness::Null,
        Nullness::Unknown => groovylint_arch::ReturnNullness::Unknown,
    }
}

/// Maps the CLI spelling to the severity type.
/// Runs the resource rules over every changelog of the project and keeps the
/// findings of the selected files.
fn append_resource_reports(
    by_path: &mut BTreeMap<PathBuf, FileReport>,
    request: &AnalysisRequest,
    liquibase: Option<&groovylint_resources::LiquibaseSettings>,
    mybatis: Option<&groovylint_resources::MybatisSettings>,
    root: &Path,
) -> Result<()> {
    let changelogs = if liquibase.is_some() {
        discovery::collect_changelogs(root, &request.exclude)?
    } else {
        Vec::new()
    };
    let mappers = if mybatis.is_some() {
        discovery::collect_mapper_xml(root, &request.exclude)?
    } else {
        Vec::new()
    };
    if changelogs.is_empty() && mappers.is_empty() {
        return Ok(());
    }
    let selected = resolve_resource_selection(request, &changelogs, &mappers);
    if selected.is_empty() {
        return Ok(());
    }

    if let Some(settings) = liquibase {
        let (files, texts) = read_resources(&changelogs, root);
        let findings = groovylint_resources::check_liquibase(&files, &selected, settings);
        push_resource_findings(
            by_path,
            findings,
            settings.severity.unwrap_or(Severity::Warning),
            "liquibase",
            &texts,
        );
    }
    if let Some(settings) = mybatis {
        let (files, texts) = read_resources(&mappers, root);
        let findings = groovylint_resources::check_mybatis(&files, &selected, settings);
        push_resource_findings(
            by_path,
            findings,
            settings.severity.unwrap_or(Severity::Warning),
            "mybatis",
            &texts,
        );
    }
    Ok(())
}

fn read_resources(
    paths: &[PathBuf],
    root: &Path,
) -> (
    Vec<groovylint_resources::ResourceFile>,
    BTreeMap<PathBuf, String>,
) {
    let mut files = Vec::new();
    let mut texts = BTreeMap::new();
    for path in paths {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        texts.insert(path.clone(), text.clone());
        let display = relative_path(path, root);
        let module = groovylint_semantics::module_for(path, root);
        files.push(groovylint_resources::ResourceFile {
            path: path.clone(),
            display,
            module,
            text,
        });
    }
    (files, texts)
}

fn push_resource_findings(
    by_path: &mut BTreeMap<PathBuf, FileReport>,
    findings: Vec<groovylint_resources::ResourceFinding>,
    severity: Severity,
    kind: &str,
    texts: &BTreeMap<PathBuf, String>,
) {
    for finding in findings {
        let diagnostic = Diagnostic::new(
            finding.rule,
            severity,
            finding.message,
            groovylint_core::Span::new(finding.start, finding.start + 1),
        )
        .with_kind(kind);
        let path = finding.path;
        let text = texts.get(&path).cloned().unwrap_or_default();
        by_path
            .entry(path.clone())
            .or_insert_with(|| FileReport {
                source: SourceFile::new(path, text),
                diagnostics: Vec::new(),
            })
            .diagnostics
            .push(diagnostic);
    }
}

/// Expands `--resource` into the selected resources; an empty list means all of
/// them on a full run and none on a changed-only run.
fn resolve_resource_selection(
    request: &AnalysisRequest,
    changelogs: &[PathBuf],
    mappers: &[PathBuf],
) -> std::collections::BTreeSet<PathBuf> {
    use std::collections::BTreeSet;

    let context: Vec<&PathBuf> = changelogs.iter().chain(mappers).collect();
    if request.resources.is_empty() {
        if request.changed.requested() {
            return BTreeSet::new();
        }
        return context.into_iter().cloned().collect();
    }

    let mut selected = BTreeSet::new();
    for path in &request.resources {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        if canonical.is_dir() {
            for file in &context {
                if file.starts_with(&canonical) {
                    selected.insert((*file).clone());
                }
            }
            continue;
        }
        if context.iter().any(|file| **file == canonical) {
            selected.insert(canonical);
        } else {
            eprintln!(
                "warning: --resource {} is neither a Liquibase changelog nor a MyBatis mapper",
                path.display()
            );
        }
    }
    selected
}

fn fail_on_severity(arg: cli::FailOnArg) -> Severity {
    match arg {
        cli::FailOnArg::Info => Severity::Info,
        cli::FailOnArg::Warning => Severity::Warning,
        cli::FailOnArg::Error => Severity::Error,
    }
}

/// The analyzers selected by the command and the configuration file.
struct ResolvedAnalysis {
    engine: Option<Engine>,
    fail_on: Option<Severity>,
    arch: Option<groovylint_arch::ArchConfig>,
    nullcheck: Option<NullcheckRequest>,
    liquibase: Option<groovylint_resources::LiquibaseSettings>,
    mybatis: Option<groovylint_resources::MybatisSettings>,
    visibility: EnumVisibility,
    baseline: Option<PathBuf>,
}

/// Resolves flags and configuration files into the analyzers this run executes.
fn resolve_analysis(
    request: &AnalysisRequest,
    registry: &RuleRegistry,
) -> Result<ResolvedAnalysis> {
    let (configuration, legacy_arch) = load_configuration(request)?;
    let engine = resolve_engine(
        request,
        configuration.as_ref(),
        legacy_arch.as_ref(),
        registry,
    )?;
    let architecture = resolve_architecture(request, configuration.as_ref(), legacy_arch)?;
    let nullcheck = resolve_nullcheck(request, configuration.as_ref());
    let liquibase = configuration
        .as_ref()
        .and_then(|config| config.liquibase.clone());
    let mybatis = configuration
        .as_ref()
        .and_then(|config| config.mybatis.clone());

    if request.analyzers == Analyzers::All
        && engine.is_none()
        && architecture.is_none()
        && nullcheck.is_none()
        && liquibase.is_none()
        && mybatis.is_none()
    {
        bail!(
            "analyze requires at least one analyzer: configure [rules], [architecture] or [nullcheck], or pass --rules/--arch-config/--nullcheck"
        );
    }

    let baseline = request.baseline.clone().or_else(|| {
        configuration
            .as_ref()
            .and_then(|config| config.baseline.clone())
    });
    let visibility = configuration
        .as_ref()
        .map_or_else(EnumVisibility::default, |config| {
            config.project.enum_visibility.clone()
        });
    let fail_on = request
        .fail_on
        .or_else(|| configuration.as_ref().and_then(|config| config.fail_on));

    Ok(ResolvedAnalysis {
        engine,
        fail_on,
        arch: architecture,
        nullcheck,
        liquibase,
        mybatis,
        visibility,
        baseline,
    })
}

/// Loads `--config`, splitting a native configuration from a standalone
/// architecture file.
fn load_configuration(
    request: &AnalysisRequest,
) -> Result<(
    Option<config::ResolvedConfig>,
    Option<groovylint_arch::ArchConfig>,
)> {
    let mut configuration = None;
    let mut legacy_arch = None;
    if let Some(path) = &request.config {
        match config::load_any(path)? {
            config::Loaded::Config(loaded) => {
                print_config_warnings(&loaded);
                configuration = Some(*loaded);
            }
            config::Loaded::Architecture(arch) => legacy_arch = Some(arch),
        }
    }
    Ok((configuration, legacy_arch))
}

/// Builds the rule engine, or `None` when the command does not run rules.
fn resolve_engine(
    request: &AnalysisRequest,
    configuration: Option<&config::ResolvedConfig>,
    legacy_arch: Option<&groovylint_arch::ArchConfig>,
    registry: &RuleRegistry,
) -> Result<Option<Engine>> {
    if request.analyzers == Analyzers::Arch {
        return Ok(None);
    }
    if request.analyzers == Analyzers::Rules
        && legacy_arch.is_some()
        && let Some(path) = &request.config
    {
        bail!(
            "`{}` is an architecture configuration, not a ruleset",
            path.display()
        );
    }

    let mut selection = configuration
        .map(|config| config.rules.clone())
        .filter(|rules| !rules.is_empty());
    let mut ruleset_label = request
        .config
        .as_ref()
        .map_or_else(String::new, |path| path.display().to_string());
    if selection.is_none()
        && let Some(source) = &request.rules
    {
        match source {
            RuleSource::DefaultBasic => {
                selection = Some(config::default_basic_config().rules);
                ruleset_label = config::default_ruleset_display_path().display().to_string();
            }
            RuleSource::File(path) => match config::load_any(path)? {
                config::Loaded::Config(loaded) => {
                    print_config_warnings(&loaded);
                    selection = Some(loaded.rules);
                    ruleset_label = path.display().to_string();
                }
                config::Loaded::Architecture(_) => {
                    bail!(
                        "`{}` is an architecture configuration, not a ruleset",
                        path.display()
                    );
                }
            },
        }
    }

    let engine = selection.map(|selection| Engine::from_entries(registry, &selection.rules));
    let has_resources =
        configuration.is_some_and(|config| config.liquibase.is_some() || config.mybatis.is_some());
    if request.analyzers == Analyzers::Rules && engine.is_none() && !has_resources {
        bail!("`check` needs a ruleset: `{ruleset_label}` has no [rules] entries");
    }
    report_unsupported_rules(engine.as_ref(), &ruleset_label);
    Ok(engine)
}

/// Picks the architecture rules, honouring the flag before the configuration.
fn resolve_architecture(
    request: &AnalysisRequest,
    configuration: Option<&config::ResolvedConfig>,
    legacy_arch: Option<groovylint_arch::ArchConfig>,
) -> Result<Option<groovylint_arch::ArchConfig>> {
    if request.analyzers == Analyzers::Rules {
        if let Some(config) = configuration
            && (config.architecture.is_some() || config.nullcheck.enabled)
        {
            eprintln!(
                "note: `check` runs lint rules only; [architecture] and [nullcheck] were ignored (use `analyze`)"
            );
        }
        return Ok(None);
    }

    let from_flag = match &request.arch_config {
        Some(path) => Some(load_architecture(path)?),
        None => None,
    };
    let architecture = from_flag
        .or(legacy_arch)
        .or_else(|| configuration.and_then(|config| config.architecture.clone()));
    if request.analyzers == Analyzers::Arch && architecture.is_none() {
        bail!(
            "no architecture configuration: `{}` has no [architecture] section",
            request.config.as_ref().map_or_else(
                || "the command line".to_string(),
                |path| path.display().to_string()
            )
        );
    }
    if request.analyzers == Analyzers::Arch
        && let Some(config) = configuration
        && !config.rules.is_empty()
    {
        eprintln!(
            "note: `arch` runs architecture rules only; [rules] were ignored (use `analyze`)"
        );
    }
    Ok(architecture)
}

/// Picks the nullness request, honouring the flag before the configuration.
fn resolve_nullcheck(
    request: &AnalysisRequest,
    configuration: Option<&config::ResolvedConfig>,
) -> Option<NullcheckRequest> {
    if request.analyzers != Analyzers::All {
        return None;
    }
    request.nullcheck.clone().or_else(|| {
        configuration
            .filter(|config| config.nullcheck.enabled)
            .map(|config| nullcheck_request(&config.nullcheck))
    })
}

fn print_config_warnings(config: &config::ResolvedConfig) {
    for warning in &config.warnings {
        eprintln!("warning: {warning}");
    }
}

fn report_unsupported_rules(engine: Option<&Engine>, label: &str) {
    let Some(engine) = engine else {
        return;
    };
    let mut unknown = Vec::new();
    let mut unimplemented = 0;
    for id in engine.unsupported() {
        if id.starts_with("org.codenarc.") {
            unimplemented += 1;
        } else {
            unknown.push(id.clone());
        }
    }
    for id in unknown {
        eprintln!("warning: unknown rule `{id}` in {label}");
    }
    if unimplemented > 0 {
        eprintln!(
            "note: {} rule(s) enabled from {label}; {unimplemented} CodeNarc rule(s) are not implemented yet and were skipped",
            engine.rule_count()
        );
    }
}

fn load_architecture(path: &Path) -> Result<groovylint_arch::ArchConfig> {
    match config::load_any(path)? {
        config::Loaded::Architecture(arch) => Ok(arch),
        config::Loaded::Config(loaded) => loaded
            .architecture
            .ok_or_else(|| anyhow::anyhow!("`{}` has no [architecture] section", path.display())),
    }
}

fn nullcheck_request(settings: &config::NullcheckSettings) -> NullcheckRequest {
    let mode = match settings.mode {
        config::NullnessMode::Conservative => groovylint_analysis::nullability::Mode::Conservative,
        config::NullnessMode::Inferred => groovylint_analysis::nullability::Mode::Inferred,
        config::NullnessMode::Strict => groovylint_analysis::nullability::Mode::Strict,
    };
    NullcheckRequest {
        mode,
        contracts: settings.contracts.clone(),
        marked_only: settings.marked_only,
        initialization_check: settings.initialization_check,
    }
}

fn collect_analysis(request: &AnalysisRequest) -> Result<Analysis> {
    let registry = RuleRegistry::builtin();
    let ResolvedAnalysis {
        engine,
        fail_on,
        arch,
        nullcheck,
        liquibase,
        mybatis,
        visibility,
        baseline,
    } = resolve_analysis(request, &registry)?;

    let arch_plan = arch.as_ref().map(groovylint_arch::fact_plan);
    let null = nullcheck.as_ref();
    let null_options = groovylint_analysis::nullcheck::Options {
        initialization_check: null.is_some_and(|null| null.initialization_check),
    };

    let root = request.project_root.as_ref().map_or_else(
        || project_root(&request.paths),
        |path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
    );
    let discovery_paths: Vec<PathBuf> = match &request.project_root {
        Some(path) => vec![path.clone()],
        None => request.paths.clone(),
    };
    let changed_requested = request.changed.requested();
    let (selected, filter) = select_files(&request.paths, &request.changed, &request.exclude)?;
    let selected: Vec<PathBuf> = selected
        .into_iter()
        .map(|path| fs::canonicalize(&path).unwrap_or(path))
        .collect();
    let selected_set: std::collections::BTreeSet<PathBuf> = selected.iter().cloned().collect();

    let project_needs = engine
        .as_ref()
        .map_or(ProjectIndexNeeds::EMPTY, Engine::project_needs);
    // A prebuilt index removes the need to discover the full project for the
    // enum/I18nText pass. Architecture still needs the universe for its path index.
    let load_index = !project_needs.is_empty() && request.project_index.is_some();
    let needs_full_universe =
        changed_requested && (arch.is_some() || (!project_needs.is_empty() && !load_index));
    let all_files: Option<Vec<PathBuf>> = if needs_full_universe {
        // Architecture and cross-file rules need the full declaration universe;
        // only the selected files are reported on.
        let (all, _) = select_files(
            &discovery_paths,
            &changed::ChangedArgs::default(),
            &request.exclude,
        )?;
        Some(
            all.into_iter()
                .map(|path| fs::canonicalize(&path).unwrap_or(path))
                .collect(),
        )
    } else {
        None
    };
    let universe: Vec<PathBuf> = all_files.clone().unwrap_or_else(|| selected.clone());
    let arch_needs_full = arch
        .as_ref()
        .is_some_and(groovylint_arch::ArchConfig::needs_full_graph);
    let files: Vec<PathBuf> = if arch.is_some() && changed_requested {
        if arch_needs_full {
            universe.clone()
        } else {
            let index = PathIndex::build(&universe);
            let closure = selective::closure(&selected, &index);
            eprintln!(
                "arch: selective universe: {} changed file(s) + {} referenced file(s) of {}",
                selected.len(),
                closure.len(),
                universe.len()
            );
            let mut files = selected.clone();
            files.extend(closure);
            files.sort();
            files.dedup();
            files
        }
    } else {
        selected.clone()
    };
    let index_files: Vec<PathBuf> = universe;
    if files.is_empty() {
        // A resource-only run still has work: the XML rules do not need a
        // Groovy source file.
        let mut by_path = BTreeMap::new();
        if liquibase.is_some() || mybatis.is_some() {
            append_resource_reports(
                &mut by_path,
                request,
                liquibase.as_ref(),
                mybatis.as_ref(),
                &root,
            )?;
        }
        let mut reports: Vec<FileReport> = by_path.into_values().collect();
        for report in &mut reports {
            report
                .diagnostics
                .sort_by_key(|diagnostic| diagnostic.span.start);
        }
        reports.sort_by(|left, right| left.source.path().cmp(right.source.path()));
        return Ok(Analysis {
            reports,
            root,
            filter,
            baseline,
            fail_on,
        });
    }

    let threads = request
        .threads
        .unwrap_or_else(|| available_parallelism().map_or(1, std::num::NonZeroUsize::get));
    if threads == 0 {
        bail!("--threads must be greater than zero");
    }
    let pool = ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .context("failed to create worker thread pool")?;

    let project_index = if project_needs.is_empty() {
        groovylint_semantics::ProjectIndex::default()
    } else if let Some(path) = &request.project_index {
        let index = project_index::read_index(path)?;
        eprintln!(
            "project index: loaded {} enum constant(s), {} i18n producer(s), {} i18n sink(s) from {}",
            index.enums.constant_count(),
            index.i18n.producer_count(),
            index.i18n.sink_count(),
            path.display()
        );
        index
    } else {
        let indexed = project_index::build(&pool, &index_files, &root, project_needs);
        eprintln!(
            "project index: {} enum constant(s), {} i18n producer(s), {} i18n sink(s) from {} file(s)",
            indexed.index.enums.constant_count(),
            indexed.index.i18n.producer_count(),
            indexed.index.i18n.sink_count(),
            indexed.files,
        );
        indexed.index
    };
    let mut project_index = project_index;
    if project_needs.contains(ProjectIndexNeeds::TYPES) {
        project_index.types = project_index::build_types(&pool, &index_files, &selected, &root);
    }
    let engine = engine.map(|engine| {
        engine.with_project_index(Arc::new(project_index.with_enum_visibility(visibility)))
    });
    let empty_engine = Engine::empty();
    let facts_engine = engine.as_ref().unwrap_or(&empty_engine);

    let build_changed = selected_set.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| matches!(name, "build.gradle" | "settings.gradle"))
    });
    let cache = request
        .cache_dir
        .as_ref()
        .map(|path| cache::FactCache::new(cache::normalize_dir(path)));
    let cached = if build_changed {
        cache::CachedFacts::default()
    } else {
        cache
            .as_ref()
            .map_or_else(cache::CachedFacts::default, cache::FactCache::load)
    };
    let parse_files: Vec<PathBuf> = files
        .iter()
        .filter(|path| {
            selected_set.contains(*path)
                || !cached.symbols.contains_key(*path)
                || !cached.references.contains_key(*path)
        })
        .cloned()
        .collect();

    let collect_returns = arch
        .as_ref()
        .is_some_and(groovylint_arch::ArchConfig::needs_return_nullness);
    let outcomes = pool.install(|| {
        parse_files
            .par_iter()
            .map(|path| {
                let selected_path = selected_set.contains(path);
                let file_facts_engine = if selected_path {
                    facts_engine
                } else {
                    // Facts for an unchanged file are collected without running
                    // rules: their diagnostics could never be reported.
                    &empty_engine
                };
                analyze_unified_file(
                    path,
                    selected_path.then_some(engine.as_ref()).flatten(),
                    file_facts_engine,
                    facts_plan_for(arch_plan, selected_path),
                    selected_path && null.is_some(),
                    null.map_or(
                        groovylint_analysis::nullability::Mode::Conservative,
                        |null| null.mode,
                    ),
                    null.and_then(|null| null.contracts.as_deref()),
                    null_options,
                    null.is_some_and(|null| null.marked_only),
                    collect_returns,
                    &root,
                )
            })
            .collect::<Result<Vec<_>>>()
    })?;

    let outcomes_by_path: BTreeMap<PathBuf, UnifiedFileOutcome> = outcomes
        .into_iter()
        .map(|outcome| (outcome.source.path().to_path_buf(), outcome))
        .collect();
    let mut symbols = Vec::with_capacity(files.len());
    for path in &files {
        if let Some(cached) = cached.symbols.get(path)
            && !selected_set.contains(path)
        {
            symbols.push(cached.clone());
        } else if let Some(outcome) = outcomes_by_path.get(path)
            && let Some(facts) = &outcome.facts
        {
            symbols.push(facts.symbols());
        }
    }
    let mut references = Vec::with_capacity(files.len());
    for path in &files {
        if let Some(cached) = cached.references.get(path)
            && !selected_set.contains(path)
        {
            references.push(cached.clone());
        } else if let Some(outcome) = outcomes_by_path.get(path)
            && let Some(facts) = &outcome.facts
            && facts
                .plan
                .contains(groovylint_semantics::FactPlan::TYPE_REFS)
        {
            // Only complete reference facts may enter the project or the cache:
            // a file parsed with declaration-only facts has no edges to offer,
            // and caching that emptiness would hide its edges from a later run.
            references.push(facts.reference_facts());
        }
    }
    if let Some(cache) = &cache {
        match cache.save(symbols.clone(), references.clone()) {
            Ok(saved) => {
                let mut stats = cached.stats;
                stats.misses = parse_files
                    .iter()
                    .filter(|path| !selected_set.contains(*path))
                    .count();
                stats.saved_symbols = saved.saved_symbols;
                stats.saved_references = saved.saved_references;
                eprintln!(
                    "cache: {} symbol hit(s), {} reference hit(s), {} miss(es), {} invalidated, {} symbol(s) saved",
                    stats.symbol_hits,
                    stats.reference_hits,
                    stats.misses,
                    stats.invalidated,
                    stats.saved_symbols
                );
            }
            Err(error) => eprintln!("warning: failed to write fact cache: {error:#}"),
        }
    }
    let mut return_nullness = BTreeMap::new();
    for outcome in outcomes_by_path.values() {
        let Some(facts) = &outcome.facts else {
            continue;
        };
        for class in &facts.classes {
            for method in &class.methods {
                let span = (method.span.start, method.span.end);
                if let Some(value) = outcome.return_nullness.get(&span).copied() {
                    return_nullness.insert(method.id(), arch_return_nullness(value));
                }
            }
        }
    }
    let mut by_path: BTreeMap<PathBuf, FileReport> = outcomes_by_path
        .into_values()
        .filter(|outcome| selected_set.contains(outcome.source.path()))
        .map(|outcome| {
            (
                outcome.source.path().to_path_buf(),
                FileReport {
                    source: outcome.source,
                    diagnostics: outcome.diagnostics,
                },
            )
        })
        .collect();
    if let Some(config) = arch.as_ref() {
        let mut project = groovylint_arch::Project::from_parts(&root, symbols, references);
        project.set_method_return_nullness(return_nullness);
        let mode = if changed_requested && !arch_needs_full {
            groovylint_arch::RunMode::Changed
        } else {
            groovylint_arch::RunMode::Full
        };
        let report = groovylint_arch::check_in(config, &project, mode);
        if mode == groovylint_arch::RunMode::Changed && report.skipped_global > 0 {
            eprintln!(
                "arch: skipped {} global rule(s) in changed mode; run without --changed-* for the full graph",
                report.skipped_global
            );
        }
        for finding in report.findings {
            if changed_requested && !selected_set.contains(&finding.path) {
                continue;
            }
            let severity = finding.severity;
            let mut diagnostic =
                Diagnostic::new(finding.rule, severity, finding.message, finding.span)
                    .with_kind("arch");
            if let Some(help) = finding.help {
                diagnostic = diagnostic.with_help(help);
            }
            let path = finding.path.clone();
            by_path
                .entry(path.clone())
                .or_insert_with(|| FileReport {
                    source: SourceFile::new(
                        path.clone(),
                        fs::read_to_string(&path).unwrap_or_default(),
                    ),
                    diagnostics: Vec::new(),
                })
                .diagnostics
                .push(diagnostic);
        }
    }
    if liquibase.is_some() || mybatis.is_some() {
        append_resource_reports(
            &mut by_path,
            request,
            liquibase.as_ref(),
            mybatis.as_ref(),
            &root,
        )?;
    }
    let mut reports: Vec<FileReport> = by_path.into_values().collect();
    for report in &mut reports {
        report.diagnostics.sort_by(|left, right| {
            left.span
                .start
                .cmp(&right.span.start)
                .then_with(|| left.rule.cmp(&right.rule))
                .then_with(|| left.message.cmp(&right.message))
        });
    }
    reports.sort_by(|left, right| left.source.path().cmp(right.source.path()));
    Ok(Analysis {
        reports,
        root,
        filter,
        baseline,
        fail_on,
    })
}

fn apply_baseline(
    reports: &mut [FileReport],
    root: &Path,
    baseline: &baseline::Baseline,
    show_baselined: bool,
    scope: Option<&std::collections::BTreeSet<String>>,
) -> baseline::FilterStats {
    let mut items = Vec::new();
    for (report_index, report) in reports.iter().enumerate() {
        let path = relative_path(report.source.path(), root);
        for (diagnostic_index, diagnostic) in report.diagnostics.iter().enumerate() {
            items.push(baseline::Item {
                fingerprint: baseline::Fingerprint::new(
                    &diagnostic.kind,
                    &diagnostic.rule,
                    &path,
                    &diagnostic.message,
                ),
                value: (report_index, diagnostic_index),
            });
        }
    }
    let (new, accepted, stats) = baseline::filter_keep_scoped(baseline, items, scope);
    let keep: std::collections::BTreeSet<_> = if show_baselined {
        new.into_iter().chain(accepted).collect()
    } else {
        new.into_iter().collect()
    };
    for (report_index, report) in reports.iter_mut().enumerate() {
        let mut index = 0;
        report.diagnostics.retain(|_| {
            let keep = keep.contains(&(report_index, index));
            index += 1;
            keep
        });
    }
    stats
}

fn apply_baseline_option(
    reports: &mut [FileReport],
    root: &Path,
    path: Option<&Path>,
    show_baselined: bool,
    scope: Option<&std::collections::BTreeSet<String>>,
) -> Result<Option<baseline::FilterStats>> {
    let Some(path) = path else {
        return Ok(None);
    };
    let baseline = baseline::Baseline::load(path)?;
    let stats = apply_baseline(reports, root, &baseline, show_baselined, scope);
    eprintln!(
        "baseline: {} accepted, {} new, {} stale",
        stats.matched, stats.new, stats.stale
    );
    Ok(Some(stats))
}

fn baseline_failed(stats: Option<baseline::FilterStats>) -> bool {
    stats.is_some_and(|stats| stats.new > 0 || stats.stale > 0)
}

fn run_failed(
    summary: Summary,
    stats: Option<baseline::FilterStats>,
    fail_on: Option<Severity>,
) -> bool {
    if stats.is_some() {
        return baseline_failed(stats);
    }
    match fail_on {
        Some(Severity::Error) => summary.errors > 0,
        Some(Severity::Warning) => summary.errors + summary.warnings > 0,
        Some(Severity::Info) | None => summary.total() > 0,
    }
}

fn relative_path(path: &Path, root: &Path) -> String {
    let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    canonical_path
        .strip_prefix(&canonical_root)
        .unwrap_or(&canonical_path)
        .to_string_lossy()
        .replace('\\', "/")
}

struct UnifiedFileOutcome {
    source: SourceFile,
    diagnostics: Vec<Diagnostic>,
    facts: Option<groovylint_semantics::FileFacts>,
    /// Method declaration span -> joined return nullness.
    return_nullness: BTreeMap<(usize, usize), groovylint_analysis::nullability::Nullness>,
}

#[allow(clippy::too_many_arguments)]
fn analyze_unified_file(
    path: &Path,
    engine: Option<&Engine>,
    facts_engine: &Engine,
    arch_plan: Option<groovylint_semantics::FactPlan>,
    null_enabled: bool,
    null_mode: groovylint_analysis::nullability::Mode,
    contracts_path: Option<&Path>,
    null_options: groovylint_analysis::nullcheck::Options,
    marked_only: bool,
    collect_returns: bool,
    root: &Path,
) -> Result<UnifiedFileOutcome> {
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let source = SourceFile::new(path.to_path_buf(), text);
    let parsed = match parse(source.text()) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Ok(UnifiedFileOutcome {
                source,
                diagnostics: vec![parse_error(&error)],
                facts: None,
                return_nullness: BTreeMap::new(),
            });
        }
    };

    let mut diagnostics = Vec::new();
    let mut facts = None;
    if let Some(plan) = arch_plan
        && is_arch_source(path)
    {
        let analysis = facts_engine.lint_with_facts(
            &source,
            &parsed,
            &groovylint_semantics::module_for(path, root),
            plan,
        );
        if engine.is_some() {
            diagnostics.extend(analysis.diagnostics);
        }
        facts = analysis.facts;
    } else if let Some(engine) = engine {
        diagnostics.extend(engine.lint(&source, &parsed));
    }

    if null_enabled {
        diagnostics.extend(analyze_nullness_parsed(
            path,
            &parsed,
            null_mode,
            contracts_path,
            null_options,
            marked_only,
        )?);
    }

    let return_nullness = if collect_returns {
        let defaults = package_defaults(path);
        let contracts = groovylint_analysis::contracts::registry_with_defaults(
            &parsed.script,
            contracts_path,
            defaults,
        )
        .map_err(|error| anyhow::anyhow!("cannot build nullness contracts: {error}"))?;
        groovylint_analysis::nullcheck::method_return_nullness(
            &parsed.script,
            null_mode,
            contracts,
            defaults,
            null_options,
        )
    } else {
        BTreeMap::new()
    };

    Ok(UnifiedFileOutcome {
        source,
        diagnostics,
        facts,
        return_nullness,
    })
}

/// Facts plan for one file: full facts for files whose findings are reported,
/// declaration-only facts for the rest.
///
/// A changed run reports only findings in the changed files, so the reference
/// edges of unchanged files cannot produce a reported finding; they only feed
/// global rules (`acyclic`, `children`, `counts`), which are full-mode rules.
/// Collecting them still costs most of the analysis time, so they are skipped.
fn facts_plan_for(
    plan: Option<groovylint_semantics::FactPlan>,
    selected: bool,
) -> Option<groovylint_semantics::FactPlan> {
    plan.map(|plan| {
        if selected {
            plan
        } else {
            groovylint_semantics::FactPlan::SYMBOLS
        }
    })
}

fn parse_error(error: &groovylint_syntax::parser::ParseError) -> Diagnostic {
    Diagnostic::new(
        "ParseError",
        Severity::Error,
        format!("failed to parse Groovy source: {}", error.message),
        error.span,
    )
    .with_help(
        "The parser currently supports a subset of Groovy; report this file if it is valid Groovy.",
    )
}

fn analyze_nullness_parsed(
    path: &Path,
    parsed: &groovylint_syntax::parser::ParseOutput,
    mode: groovylint_analysis::nullability::Mode,
    contracts_path: Option<&Path>,
    options: groovylint_analysis::nullcheck::Options,
    marked_only: bool,
) -> Result<Vec<Diagnostic>> {
    let defaults = package_defaults(path);
    if marked_only && !is_marked(&parsed.script, defaults) {
        return Ok(Vec::new());
    }
    let contracts = groovylint_analysis::contracts::registry_with_defaults(
        &parsed.script,
        contracts_path,
        defaults,
    )
    .map_err(anyhow::Error::msg)?;
    Ok(groovylint_analysis::nullcheck::analyze_with_options(
        &parsed.script,
        mode,
        contracts,
        defaults,
        options,
    )
    .into_iter()
    .map(|finding| {
        let severity = if finding.code.starts_with("Possible") {
            Severity::Warning
        } else {
            Severity::Error
        };
        Diagnostic::new(finding.code, severity, finding.message, finding.span).with_kind("null")
    })
    .collect())
}

fn git_root(path: &Path) -> Option<PathBuf> {
    let start = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let output = std::process::Command::new("git")
        .args([
            "-C",
            &start.to_string_lossy(),
            "rev-parse",
            "--show-toplevel",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}

fn run_baseline(args: &cli::BaselineArgs) -> Result<ExitCode> {
    match &args.command {
        cli::BaselineCommand::Init(args) => {
            if args.file.exists() {
                bail!(
                    "baseline {} already exists; use `baseline update`",
                    args.file.display()
                );
            }
            let analysis = collect_analysis(&AnalysisRequest::from_analyze(&args.analysis))?;
            let current = baseline_from_reports(&analysis.reports, &analysis.root);
            current.save(&args.file)?;
            eprintln!("baseline: wrote {} occurrence(s)", current.len());
            Ok(ExitCode::SUCCESS)
        }
        cli::BaselineCommand::Update(args) => {
            let base = baseline::Baseline::load(&args.file)?;
            let analysis = collect_analysis(&AnalysisRequest::from_analyze(&args.analysis))?;
            let current = baseline_from_reports(&analysis.reports, &analysis.root);
            baseline::Baseline::verify_not_grown(&base, &current)
                .context("baseline update refuses to add debt")?;
            let pruned = base.pruned_to(&current);
            let removed = base.len().saturating_sub(pruned.len());
            pruned.save(&args.file)?;
            eprintln!("baseline: removed {removed} stale occurrence(s)");
            Ok(ExitCode::SUCCESS)
        }
        cli::BaselineCommand::Verify(args) => {
            let current = baseline::Baseline::load(&args.file)?;
            let root = git_root(&args.file).unwrap_or_else(|| project_root(&[]));
            let root = fs::canonicalize(&root).unwrap_or(root);
            let file = fs::canonicalize(&args.file).unwrap_or_else(|_| args.file.clone());
            let relative = file
                .strip_prefix(&root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["show", &format!("{}:{relative}", args.against)])
                .output()
                .with_context(|| {
                    format!(
                        "failed to read {} from git ref {}",
                        args.file.display(),
                        args.against
                    )
                })?;
            if !output.status.success() {
                bail!(
                    "failed to read {} from {}: {}",
                    args.file.display(),
                    args.against,
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            let text =
                String::from_utf8(output.stdout).context("baseline from git is not UTF-8")?;
            let base = baseline::Baseline::parse(&text, &format!("{}:{}", args.against, relative))?;
            baseline::Baseline::verify_not_grown(&base, &current)?;
            eprintln!("baseline: verification passed");
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn baseline_from_reports(reports: &[FileReport], root: &Path) -> baseline::Baseline {
    let mut baseline = baseline::Baseline::default();
    for report in reports {
        let path = relative_path(report.source.path(), root);
        for diagnostic in &report.diagnostics {
            baseline.insert(baseline::Fingerprint::new(
                &diagnostic.kind,
                &diagnostic.rule,
                &path,
                &diagnostic.message,
            ));
        }
    }
    baseline
}

fn is_arch_source(path: &Path) -> bool {
    !path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| matches!(name, "build.gradle" | "settings.gradle"))
}

fn project_root(paths: &[PathBuf]) -> PathBuf {
    let Some(first) = paths.first() else {
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    };
    let root = if first.is_dir() {
        first.clone()
    } else {
        first.parent().unwrap_or(first).to_path_buf()
    };
    fs::canonicalize(&root).unwrap_or(root)
}

fn select_files(
    paths: &[PathBuf],
    changed: &changed::ChangedArgs,
    excludes: &[String],
) -> Result<(Vec<PathBuf>, Option<String>)> {
    let excluded = if excludes.is_empty() {
        String::new()
    } else {
        format!(", excluding {}", excludes.join(" "))
    };
    let Some(set) = changed.resolve(paths)? else {
        let files = discovery::collect_files(paths, excludes)?;
        if files.is_empty() {
            eprintln!("no Groovy source files found");
        }
        let note = if excluded.is_empty() {
            None
        } else {
            Some(format!(
                "{count} file(s) checked{excluded}",
                count = files.len()
            ))
        };
        return Ok((files, note));
    };

    // Resolve the changed set instead of walking the project: enumerating every
    // file to keep a handful costs more than parsing them all.
    let selected = discovery::collect_changed(paths, set.files().iter().cloned(), excludes)?;
    let source = if set.is_git_range() {
        "changed since"
    } else {
        "listed by"
    };
    let note = format!(
        "{checked} file(s) checked, {source} {description} ({listed} path(s) in the set)",
        checked = selected.len(),
        description = set.description(),
        listed = set.files().len(),
    );
    let note = format!("{note}{excluded}");
    if selected.is_empty() {
        eprintln!("no Groovy source files to check ({note}); nothing to do");
    }
    Ok((selected, Some(note)))
}

fn filter_note(filter: Option<&String>) -> String {
    match filter {
        Some(note) => format!(" ({note})"),
        None => String::new(),
    }
}

fn is_marked(
    script: &groovylint_syntax::ast::Script,
    defaults: groovylint_analysis::nullability::Defaults,
) -> bool {
    if defaults.any() {
        return true;
    }
    script.items.iter().any(|item| match item {
        groovylint_syntax::ast::Item::Class(class) => class.annotations.iter().any(|annotation| {
            annotation == "NullMarked"
                || annotation.ends_with(".NullMarked")
                || annotation == "NonNullApi"
                || annotation.ends_with(".NonNullApi")
        }),
        _ => false,
    })
}

fn package_defaults(path: &Path) -> groovylint_analysis::nullability::Defaults {
    let Some(directory) = path.parent() else {
        return groovylint_analysis::nullability::Defaults::default();
    };
    let info = directory.join("package-info.java");
    let Ok(text) = fs::read_to_string(info) else {
        return groovylint_analysis::nullability::Defaults::default();
    };
    if text.contains("NullMarked") {
        return groovylint_analysis::nullability::Defaults::marked();
    }
    groovylint_analysis::nullability::Defaults {
        params_nonnull: text.contains("ParametersAreNonnullByDefault")
            || text.contains("NonNullApi"),
        returns_nonnull: text.contains("ReturnValuesAreNonnullByDefault")
            || text.contains("NonNullApi"),
        fields_nonnull: false,
    }
}
