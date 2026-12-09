# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.1] - 2026-12-09

### Changed

- `notReturnsNull` now joins the nullness of every return path through the
  analyzer's method summaries instead of matching only a literal `return null`.
  Local branches, assignments, ternaries, loops, try/finally and same-file
  annotations/contracts are covered; external calls without a contract remain
  `Unknown` and are not reported.

## [0.4.0] - 2026-12-09

### Added

- Architecture `notReturnsNull` constraint: methods selected by the target must
  not contain a literal `return null`. It is independent of `@NullMarked` and is
  meant for API policies such as "repository `load*` methods never return null".

## [0.3.1] - 2026-12-09

### Fixed

- Nullness analysis now evaluates a call's arguments before invalidating the
  caller's fields. A `final` field passed as an argument was reported as
  `PossibleNullArgument` because the invalidation ran first.

### Removed

- `RepositoryDelegation`; the architecture `notDelegatesTo` constraint replaces
  it and no other user relied on the rule.

## [0.3.0] - 2026-12-08

### Added

- Architecture `notDelegatesTo` constraint: selects methods with the regular
  target language and reports those whose whole body forwards to a configured
  delegate target (matched by the receiver's resolved type). Accepted shapes are
  direct return, assign-then-return (declaration or plain assignment), and a void
  call, with an allow-list of guard calls before the forwarding call.
- Method facts now carry a normalized `delegation` shape (cache format 8).

### Deprecated

- `RepositoryDelegation` is superseded by the architecture `notDelegatesTo`
  constraint and may be removed in 0.4.

## [0.2.2] - 2026-12-08

### Added

- `RepositoryDelegation`: reports a service method whose body is only parameter
  assertions followed by one `return <repository>.<query>(...)`. Such a wrapper
  adds no behaviour and callers can use the repository directly. Class suffixes,
  repository suffixes, assertion classes and query prefixes are configurable.

## [0.2.1] - 2026-12-08

### Fixed

- Architecture class targets now match a class by its simple name **or** its
  fully qualified name. A target like `name = "com.bytesforce.pub.AppContext"`
  previously never matched, so rules such as `notDependOn = ["app-context"]`
  reported nothing.

## [0.2.0] - 2026-12-08

### Added

- `[mybatis]` mapper XML checks: forbidden statement elements (`forbid`) and
  quoted SQL literals (`sql_literals`, with `allow_literals`), reported only for
  `--resource`-selected files.
- `[[liquibase.require]]`: a selected element must carry an attribute with a
  given value, with an optional `under` parent scope and `case_insensitive`
  comparison.
- Architecture `fieldType` constraint: a field must have one of the accepted
  types or a declaration kind (`kind = "enum"`), with several entries per rule.
- Module dependency rules ignore intra-module and library references, so
  `dependOnlyOn` describes project module dependencies.
- Unified configuration: `groovylint.toml` selects rules (with per-rule severity
  and properties), project-wide rule settings, architecture and nullness in one
  file; `analyze --config` drives every enabled analyzer. CodeNarc XML rulesets
  are imported into the same model instead of driving a second execution path,
  and a standalone `architecture.toml` is still accepted by `arch` and
  `analyze --arch-config`. See [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md).
- Project-wide rules `EnumLiteral` and `I18nText`, backed by a once-per-run
  declaration index that is built before the lint pass (files that cannot
  declare an enum or an `@I18nText` contract are skipped by a text filter). The
  index extent is printed as `project index: ...` so "0 findings" stays
  interpretable. See [`docs/PROJECT-RULES.md`](docs/PROJECT-RULES.md).
- `EnumLiteral` reports string literals compared through `==`, `!=`, `case`,
  `equals`/`equalsIgnoreCase` and `in [...]` when the project declares a
  code-shaped enum constant of that name. Enum visibility is configured through
  `[project.enums.visibility]`: `public_modules`, `shared_module_suffixes`
  (business shared models / clients) and explicit `allow` relationships, on top
  of same-module, same-package and import visibility.
- `I18nText` enforces the `@I18nText` contract: a parameter annotated
  `@I18nText` rejects raw text, a method annotated `@I18nText` produces it, and
  `strict = true` also reports calls that are not known producers. Local
  variables are tracked in source order and raw parameter defaults are reported.
- `RuleEntry` rule selection with severity overrides and canonical-name or
  CodeNarc-class ids; `RuleRegistry::find` resolves both.
- Test fixtures `fixtures/project-rules/` and end-to-end coverage for the
  unified configuration, strict mode, changed-files indexing and XML import
  compatibility.
- `[rules] include = ["..."]` merges other rule sets (native TOML or CodeNarc
  XML) into one selection, resolved relative to the including file with cycle
  detection; local entries win. Contract paths in `[nullcheck]` are resolved
  relative to the configuration file.
- `--project-root` on `check`, `arch`, `analyze` and `nullcheck`, so a
  per-module Gradle task computes module ids and the project-wide index from the
  build root instead of the module's source roots.
- The Gradle plugin passes `--project-root` and keys its extracted native binary
  by the binary's size/CRC, so rebuilding the same plugin version re-extracts
  instead of reusing a stale executable.

### Added

- `MyBatis` mapper XML checks: `<delete>` statements and quoted SQL literals
  (`[mybatis]` configuration, `--resource` selection, allow-listed constants).
- `[[liquibase.require]]`: positive attribute requirements with an optional
  `under` scope and case-insensitive values (for example `tenant_code` must be
  `varchar(20)` in table/column definitions).
- Architecture `fieldType` constraint: a field must have one of the accepted
  types or a declaration kind (`kind = "enum"`), with several entries per rule.
- Module dependency rules now ignore intra-module and library references, so
  `dependOnlyOn` describes project module dependencies.
- `MissingOverrideAnnotation` resolves supertypes declared in other files through
  a new project type index (`ProjectIndexNeeds::TYPES`). The index is built lazily
  from the selected files and their ancestors, so a changed-files run stays fast;
  it matches `CodeNarc`'s default-argument signature semantics (every variant must
  match), reports all matching supertypes, skips private parents and handles
  anonymous classes and `Object` methods. All 12 upstream fixtures pass, and the
  14 changed-file violations on the reference corpus now match `CodeNarc`.
- Liquibase changelog checks: an XML fact layer (`groovylint-syntax::xml`) and the
  `groovylint-resources` crate implement the `[liquibase]` policy — forbidden
  change shapes, `<rollback>` skipping, `static-checks-disable-next` suppression,
  include/includeAll tracking, orphan changelogs and "one table lives in one
  changelog". `--resource` selects the files to report on; every changelog under
  the project is read as context, so a changed file is still compared with the
  rest of its module.
- The Gradle plugin accepts `resources` and passes each file as `--resource`; the
  aggregate task takes branch-added, staged and untracked changelogs from git.
- The root `groovylint` task now runs the analyzer **once** for the whole build
  instead of depending on every module task, and accepts `changedBaseline` /
  `changedSince` / `changedCommits`. On the reference monorepo the aggregate went
  from ~15 s (per-module tasks sharing an index) to ~6 s, with one process and one
  discovery pass. Per-module `groovylint<SourceSet>` tasks remain for targeted
  runs.
- `groovylint index` is incremental: a stamp sidecar records the newest source
  mtime, so an unchanged tree skips the scan (and a touched source rebuilds it).
  A `check`/`analyze` run with `--project-index` also skips the project-wide
  discovery the enum/`@I18nText` pass would need.
- `groovylint index --project-root <dir> --output <file>` writes the project-wide
  enum/`@I18nText` index once, and `--project-index <file>` reuses it. The Gradle
  plugin registers one root `groovylintIndex` task and every module task loads
  its output, so an 11-module changed build builds the index once instead of 11
  times.
- Architecture rules can declare `scope = "local" | "edge" | "global"`; the
  scope is inferred from `acyclic`/`children`/`counts` when omitted. Findings are
  filtered by the rule's source set, so `main` rules no longer fire on test
  sources (the ArchUnit `DO_NOT_INCLUDE_TESTS` behavior).
- The Gradle plugin exposes `command.set("analyze")` (default `check`) so a module
  task can run rules, architecture and nullness from one configuration, and
  `projectIndex` to reuse an index.
- `[analysis] fail_on` and `--fail-on info|warning|error`: raise the severity a
  finding needs to fail the run, so a project can enforce one rule (for example
  `CompileStatic` as an error) while new advisory rules stay report-only.
- The Gradle plugin accepts a `baseline` file and passes it to the analyzer, so
  a branch can adopt a new blocking rule without rewriting existing code first.
- Selective architecture universe for changed-files runs: a path-only source
  index (`PathIndex`) turns imports into source files, wildcard imports expand to
  their package directory, and only one hop out is followed. A 49-file branch now
  parses ~1,000 referenced files instead of the whole project (25k), and
  `analyze` on the branch dropped from ~20 s to ~1.4 s.
- Architecture rule scopes: `local`, `edge` (default) and `global`, inferred from
  `acyclic`/`children`/`counts` when omitted. Global rules and structure groups
  are skipped in changed mode with a note; a configuration with structure groups
  keeps the full universe.
- Unchanged files now contribute declaration symbols only (no reference edges),
  and facts-only files are collected without running lint rules; a
  change to `crates/groovylint-cli/src/lib.rs` explains why the cache stays
  correct (only complete reference facts are stored).

### Fixed

- `NoJavaUtilDate` now matches CodeNarc's scope: `new Date(...)`/`new
  java.util.Date(...)` and `Date.parse`/`Date.UTC` only. A declared field,
  parameter or local of type `Date` is no longer reported (CodeNarc does not
  report it), and the message is CodeNarc's.
- `UnusedVariable` no longer reports try-with-resources header variables: the
  parser folds resources into the try body, but CodeNarc never sees them as
  declarations.
- Nullness no longer reports `UnboxingNull` for a non-primitive cast such as
  `x as List<String>`; only casts to primitive types unbox.

## [0.1.0] - 2026-12-02

### Changed

- Removed the unsupported Jenkins and Spock rule implementations and their
  registrations. Grails, Jenkins, and Spock rules are explicitly out of scope.
- Custom-rule plugin mechanisms are out of scope; only built-in rules and the
  declarative architecture DSL are planned.
- Implemented the remaining in-scope CodeNarc rules and replaced the former
  stub rules. The registry now covers 384 of 406 CodeNarc 4.0.0 classes; the
  remaining 22 are the unsupported Grails/Jenkins/Spock classes.

### Added
- CodeNarc fixture parity: fixed the harvester's assertion-list truncation and
  setup source paths, plus field-aware concurrency rules, array-return, random
  cast, ternary and unused-variable cases, plus the second pass over package
  formatting, JUnit setup/teardown, last-element access, reentrant locks,
  implicit Boolean returns, duplicate strings and deprecated Immutable. Fixture
  ledger is now 2672 matching / 144 known differences.
- Analyzer refactor: per-file facts/CFG moved to `groovylint-semantics`, and
  symbol/reference/cache identity work moved into `groovylint-arch`. Added
  opt-in rule fact planning (`Rule::facts`, `FileContext::facts`);
  `MissingOverrideAnnotation`, the JDBC reference rules, `Indentation`, the
  logger rules and `NoJavaUtilDate` are the first consumers. Fact references
  cover class literals, `instanceof`, qualified names, catch/closure types and
  script-level declarations; imports carry suppression metadata;
  `FileFacts.collections` feeds `ContainerIndex`; and local/field initializer
  facts feed the logger and date rules; declaration-type references drive
  `ImplementationAsType`, and the harvester repairs the unexpanded `$badType`
  loop placeholder. The fact cache moved to v7. CodeNarc parity is now
  2672 matching / 144 known differences; full workspace tests and clippy pass.
- Architecture rules: a typed TOML target/rule model, FileFacts extraction,
  project index, dependency graph, target matchers, most shape/dependency/
  composition constraints, a `FactPlan`, fused FileFacts collection in the
  existing AST traversal, and a `groovylint arch` command.
- Nullness analysis (`groovylint nullcheck`) with a CFG/dataflow core,
  local/field access paths, guard refinement, conservative/inferred modes,
  `@Nullable`/`@NonNull`/contract annotations, built-in JDK/collection models,
  and a TOML contract DSL. It also recognizes validation/package defaults,
  `@MonotonicNonNull`, strict field-initialisation checks, and primitive
  unboxing, generic `@Nullable` elements in for-each loops, and collection
  guard/`Map.Entry` models. Corpus-backed strict-flow, annotation, contract, and
  negative guard tests cover the current slice.


- Initial Cargo workspace with `core`, `syntax`, `analysis`, `config`, `rules`,
  and `cli` crates.
- Newline-aware Groovy lexer and recursive-descent parser for common syntax.
- Capability-based rule contracts (`TokenRule`, `AstRule`, `FileRule`) and a
  single shared AST traversal with node-interest dispatch.
- CodeNarc XML ruleset loading and vendored CodeNarc 4.0.0 `basic.xml` default.
- All 44 CodeNarc 4.0.0 `basic` rules, including the empty-block/declaration
  rules, conditional/comparison rules, API-usage rules, finally rules, and
  duplicate/cast/design rules.
- Token rule: `UnnecessarySemicolon`.
- One minimal Groovy fixture per rule and a table-driven end-to-end CLI test.
- Parallel file processing with deterministic diagnostics.
- Text and JSON output, source snippets, and lint exit codes.
- Parser, rule, config, and CLI integration tests.
- First differential validation against CodeNarc 4.0.0: the seven implemented
  `basic` rules match CodeNarc on rule name, line, and message for the bundled
  fixture.
- Gradle plugin (`io.github.heyuch.groovylint`) with per-source-set tasks,
  embedded macOS arm64 / Linux x86_64 native binaries, `check` integration, and
  configuration-cache support.
- Maven Central and Gradle Plugin Portal publication configuration plus a
  tag-driven GitHub Actions release pipeline.
- Criterion microbenchmarks and an end-to-end CodeNarc comparison harness.
- First public-corpus validation: 734 Apache Groovy files and 479 CodeNarc source
  files, with zero normalized finding differences; local median speedups of
  roughly 239x and 363x respectively on the staged corpora.
- Pinned Rust toolchain, `rustfmt`, Clippy, workspace lints, editor settings, CI,
  and Dependabot.
- Architecture notes covering the performance model, parser options, CodeNarc
  compatibility, and benchmark plan.
