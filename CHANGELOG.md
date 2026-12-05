# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
