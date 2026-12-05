//! Command-line interface for `groovylint`.

mod baseline;
mod cache;
mod changed;
mod cli;
mod discovery;
mod report;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::available_parallelism;

use anyhow::{Context, Result, bail};
use clap::Parser;
use groovylint_config as config;
use groovylint_core::{Diagnostic, Severity, SourceFile};
use groovylint_rules::{Engine, RuleRegistry};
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

struct AnalysisRequest {
    paths: Vec<PathBuf>,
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
        }
    }

    fn from_check(args: &cli::CheckArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            rules: Some(
                args.config
                    .clone()
                    .map_or(RuleSource::DefaultBasic, RuleSource::File),
            ),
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
        }
    }

    fn from_arch(args: &cli::ArchArgs) -> Self {
        Self {
            paths: args.paths.clone(),
            rules: None,
            arch_config: Some(args.config.clone()),
            nullcheck: None,
            exclude: args.exclude.clone(),
            format: args.format,
            threads: args.threads,
            baseline: args.baseline.clone(),
            show_baselined: args.show_baselined,
            cache_dir: args.cache_dir.clone(),
            keep_empty_reports: false,
            changed: args.changed.clone(),
        }
    }

    fn from_nullcheck(args: &cli::NullcheckArgs) -> Self {
        Self {
            paths: args.paths.clone(),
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
        }
    }
}

fn try_run(cli: cli::Cli) -> Result<ExitCode> {
    match cli.command {
        cli::Command::Analyze(args) => run_analyze(&args),
        cli::Command::Check(args) => run_check(&args),
        cli::Command::Nullcheck(args) => run_nullcheck(&args),
        cli::Command::Arch(args) => run_arch(&args),
        cli::Command::Baseline(args) => run_baseline(&args),
    }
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
    let (mut reports, root, filter) = collect_analysis(request)?;
    if !request.keep_empty_reports {
        reports.retain(|report| !report.diagnostics.is_empty());
    }

    let scope = request.changed.requested().then(|| {
        reports
            .iter()
            .map(|report| relative_path(report.source.path(), &root))
            .collect::<std::collections::BTreeSet<_>>()
    });
    let baseline_stats = apply_baseline_option(
        &mut reports,
        &root,
        request.baseline.as_deref(),
        request.show_baselined,
        scope.as_ref(),
    )?;

    let summary = summarize(&reports);
    match request.format {
        cli::OutputFormat::Text => {
            write_text(&reports);
            eprintln!("{}{}", summary_line(summary), filter_note(filter.as_ref()));
        }
        cli::OutputFormat::Json => print!("{}", write_json(&reports, summary)?),
    }
    if run_failed(summary, baseline_stats) {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn collect_analysis(
    request: &AnalysisRequest,
) -> Result<(Vec<FileReport>, PathBuf, Option<String>)> {
    if request.rules.is_none() && request.arch_config.is_none() && request.nullcheck.is_none() {
        bail!("analyze requires at least one of --rules, --arch-config, or --nullcheck");
    }

    let registry = RuleRegistry::builtin();
    let (engine, ruleset_label) = match request.rules.as_ref() {
        Some(RuleSource::File(path)) => {
            let ruleset = config::load(path)?;
            for warning in &ruleset.warnings {
                eprintln!("warning: {warning}");
            }
            (
                Some(Engine::from_codenarc_entries(&registry, &ruleset.entries())),
                path.display().to_string(),
            )
        }
        Some(RuleSource::DefaultBasic) => (
            Some(Engine::from_codenarc_entries(
                &registry,
                &config::default_basic().entries(),
            )),
            "rulesets/basic.xml (CodeNarc 4.0.0)".to_string(),
        ),
        None => (None, String::new()),
    };
    if let Some(engine) = &engine
        && !engine.unsupported().is_empty()
    {
        eprintln!(
            "note: {} rule(s) enabled from {ruleset_label}; {} CodeNarc rule(s) are not implemented yet and were skipped",
            engine.rule_count(),
            engine.unsupported().len()
        );
    }
    let arch = request
        .arch_config
        .as_ref()
        .map(|path| {
            let text = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            groovylint_arch::parse(&text)
                .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))
        })
        .transpose()?;
    let arch_plan = arch.as_ref().map(groovylint_arch::fact_plan);
    let empty_engine = Engine::empty();
    let facts_engine = engine.as_ref().unwrap_or(&empty_engine);
    let null = request.nullcheck.as_ref();
    let null_options = groovylint_analysis::nullcheck::Options {
        initialization_check: null.is_some_and(|null| null.initialization_check),
    };

    let root = project_root(&request.paths);
    let changed_requested = request.changed.requested();
    let (selected, filter) = select_files(&request.paths, &request.changed, &request.exclude)?;
    let selected: Vec<PathBuf> = selected
        .into_iter()
        .map(|path| fs::canonicalize(&path).unwrap_or(path))
        .collect();
    let selected_set: std::collections::BTreeSet<PathBuf> = selected.iter().cloned().collect();
    let files: Vec<PathBuf> = if arch.is_some() && changed_requested {
        // Architecture needs the full symbol universe. Only the selected files get
        // full reference facts; the rest are declaration-only.
        let (all, _) = select_files(
            &request.paths,
            &changed::ChangedArgs::default(),
            &request.exclude,
        )?;
        all.into_iter()
            .map(|path| fs::canonicalize(&path).unwrap_or(path))
            .collect()
    } else {
        selected.clone()
    };
    if files.is_empty() {
        return Ok((Vec::new(), root, filter));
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

    let outcomes = pool.install(|| {
        parse_files
            .par_iter()
            .map(|path| {
                let selected_path = selected_set.contains(path);
                analyze_unified_file(
                    path,
                    selected_path.then_some(engine.as_ref()).flatten(),
                    facts_engine,
                    arch_plan,
                    selected_path && null.is_some(),
                    null.map_or(
                        groovylint_analysis::nullability::Mode::Conservative,
                        |null| null.mode,
                    ),
                    null.and_then(|null| null.contracts.as_deref()),
                    null_options,
                    null.is_some_and(|null| null.marked_only),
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
        {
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
        let project = groovylint_arch::Project::from_parts(&root, symbols, references);
        for finding in groovylint_arch::check(config, &project) {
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
    Ok((reports, root, filter))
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

fn run_failed(summary: Summary, stats: Option<baseline::FilterStats>) -> bool {
    if stats.is_some() {
        baseline_failed(stats)
    } else {
        summary.total() > 0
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

    Ok(UnifiedFileOutcome {
        source,
        diagnostics,
        facts,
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
            let (reports, root, _) =
                collect_analysis(&AnalysisRequest::from_analyze(&args.analysis))?;
            let current = baseline_from_reports(&reports, &root);
            current.save(&args.file)?;
            eprintln!("baseline: wrote {} occurrence(s)", current.len());
            Ok(ExitCode::SUCCESS)
        }
        cli::BaselineCommand::Update(args) => {
            let base = baseline::Baseline::load(&args.file)?;
            let (reports, root, _) =
                collect_analysis(&AnalysisRequest::from_analyze(&args.analysis))?;
            let current = baseline_from_reports(&reports, &root);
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
