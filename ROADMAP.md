# groovylint Roadmap

Status: living document, last updated 2026-12-08.

This roadmap orders the work after the current CodeNarc rule-expansion phase. It
is deliberately opinionated about what to build first, what to defer, and what
not to build.

## 1. Scope decisions

### In scope

- CodeNarc 4.0.0 behavior for all non-Grails, non-Jenkins, non-Spock rules.
- A lossless syntax layer that keeps the semantic AST and a future formatter
  independent.
- Safe autofix with explicit suggestions and text edits.
- ArchUnit-like source dependency rules (deferred until real-project research):
  - module-to-module dependencies;
  - package-to-package dependencies;
  - class-to-class dependencies;
  - class-in-package and package-layering constraints;
  - cycle detection for modules/packages/slices.
- A declarative architecture DSL, with a Gradle DSL facade (deferred with the
  architecture rules).
- Flow-sensitive nullness analysis without requiring `@Nullable`.
- Incremental analysis and persistent caching after the semantic features are
  stable.
- Performance and differential testing as first-class gates.

### Explicitly out of scope

- Grails rules: all 12 Grails rule classes.
- Jenkins rules: all 7 Jenkins rule classes.
- Spock rules: all 3 Spock rule classes.
- Windows and Intel macOS distribution for now (see
  [`docs/DISTRIBUTION.md`](docs/DISTRIBUTION.md) for the platform matrix that
  replaces this restriction once the binary ships as its own artifact).
- A full Groovy compiler, bytecode generator, or complete nominal type system.
- Exact ArchUnit bytecode-level semantics in the first architecture release.
- Whole-program sound nullness for dynamic Groovy and external libraries.
- In-process execution of arbitrary Groovy scripts as rules.
- Custom-rule plugin mechanisms (in-process, native ABI, or external process).
- A formatter implementation in the near-term milestones. The syntax layer is
  made formatter-ready, but the formatter is a later milestone.
- Language-server integration in this roadmap.

## 2. Current baseline

CodeNarc 4.0.0 exposes **406 concrete rule classes** across its 24 rulesets.
The current registry contains:

| Item | Count |
|---|---:|
| Registered entries | 386 |
| Unique registered CodeNarc rule classes | 384 |
| Project rules (non-CodeNarc) | 2 |
| CodeNarc 4.0.0 classes not registered | 22 |
| Grails classes removed (unsupported) | 12 |
| Jenkins classes removed (unsupported) | 7 |
| Spock classes removed (unsupported) | 3 |
| Non-framework/non-Spock missing rules | 0 |
| Non-framework/non-Spock registered stubs/partial | 0 |
| In-scope target | 384 |

All in-scope CodeNarc 4.0.0 rules are registered. The 22 unregistered classes are
the unsupported Grails, Jenkins, and Spock rules. The
`ThrowExceptionFromFinallyBlock` duplicate registration has been removed.

The detailed missing-rule list is in [`docs/COVERAGE.md`](docs/COVERAGE.md).

### What “implemented” means

A rule is only counted as implemented when:

1. it is registered under the correct CodeNarc class name;
2. it has at least one positive fixture;
3. it has at least one negative fixture (does not report an equivalent clean
   case);
4. its configured properties are honoured;
5. it passes differential validation against CodeNarc 4.0.0 on a fixture and,
   where practical, a real corpus.

Coverage is not the same as behavioral parity. The newly added rules have smoke
and unit coverage, but many still need broader CodeNarc positive/negative fixtures
and corpus differential validation.

## 3. Target architecture

The current pipeline is per-file and AST-only. Architecture, autofix, and
nullness need facts that are computed once and shared.

```text
source
  -> lossless lexer (tokens + trivia)
  -> parser events
      -> semantic AST                         (rules, analysis)
      -> lossless CST                         (autofix, formatter)
  -> FileFacts                                (classes, imports, references)
  -> ProjectIndex                             (symbols, packages, modules)
  -> DependencyGraph
  -> ProjectRule / ArchitectureRule
  -> CFG per method
  -> data-flow / nullness
  -> FixEngine (text edits)                  (autofix)
  -> per-rule/file-facts/project caches      (incremental mode)
```

New core concepts:

- `Trivia` and lossless tokens: comments, whitespace, shebang, line endings.
- `SyntaxNode`/CST: exact source reconstruction for formatting and safe edits.
- `FileFacts`: immutable per-file summary; project rules do not need the AST.
- `ProjectIndex`: class/package/module symbols and containment.
- `DependencyGraph`: typed edges with source spans.
- `ProjectRule`: a rule capability that runs once over the project.
- `Cfg` and a worklist data-flow framework: on-demand per method.
- `TextEdit`/`Fix`: explicit source edits with safety levels.
- `FixEngine`: selection, conflict handling, application, reparse, re-lint.
- `RuleStatus`: `Implemented`, `Partial`, `Stub`, `Excluded`, `Missing`.
- `Fixability`: `None`, `Suggestion`, `Safe`, `Unsafe`.
- Cache keys and incremental invalidation for per-file results, file facts, and
  project graphs.

The CLI must be able to run in two modes:

- **file mode**: current behavior, all per-file rules, no project graph;
- **project mode**: build the index and run project rules; enabled automatically
  when architecture/nullness rules are configured.

## 4. Milestones

Estimates are rough person-weeks for one experienced engineer and exclude large
parser regressions.

### M0 — Coverage accounting and cleanup (0.2, 2–3 days)

- Add `RuleStatus` to metadata and a `groovylint rules --coverage` command.
- Keep the unsupported Grails, Jenkins, and Spock rules out of the registry; CI
  must reject re-registering them.
- Keep the duplicate `ThrowExceptionFromFinallyBlock` registration removed.
- Add `Fixability` metadata (the edit engine itself lands in M3).
- Add a generated coverage test so the expected 384-rule target cannot silently
  regress.
- Add negative fixtures for every currently implemented rule.
- Correct the stale rule-count references in existing documentation.

Exit criteria:

- `groovylint rules --coverage --format json` reports exact counts by status and
  fixability.
- CI fails if a rule is added/removed without updating the expected manifest.
- No duplicate CodeNarc classes.

### M1 — Complete non-framework, non-Spock CodeNarc behavior (0.3, completed 2026-11-25)

Implemented the 66 missing non-framework/non-Spock rules and replaced the 8
former stubs. All 384 in-scope classes are now registered; behavioral parity
fixtures are still being expanded.

Suggested batches:

1. **Groovy idioms and unnecessary code (40 rules)**
   - all 33 `groovyism` rules;
   - all 7 missing `unnecessary` rules.
2. **Low-cost structure rules (14 rules)**
   - `dry` 2;
   - `formatting` 2;
   - `convention` 5;
   - `design` 5.
3. **Metrics and remaining singles (12 rules)**
   - `size` 7;
   - `SynchronizedOnThis`;
   - `CatchThrowable`;
   - `MisorderedStaticImports`;
   - `FactoryMethodName`;
   - `JavaIoPackageAccess`.
4. **Stubs (8 rules)**
   - `Indentation`;
   - `BusyWait`;
   - `DoubleCheckedLocking`;
   - `InconsistentPropertyLocking`;
   - `InconsistentPropertySynchronization`;
   - `NoScriptBindings`;
   - `ExceptionNotThrown`;
   - `IllegalClassMember`.

Exit criteria:

- 384/384 in-scope classes have an implementation and smoke coverage.
- Differential tests pass for all rule fixtures.
- On the benchmark corpus, no unexplained CodeNarc-only findings.
- No performance regression beyond the agreed budget.

### M2 — Lossless syntax foundation (0.4, 2–3 weeks)

Make the syntax layer ready for autofix and a future formatter without coupling
the formatter to rules.

- Add trivia-preserving tokenization: whitespace, line comments, block comments,
  shebang, newlines.
- Add a lossless CST with exact source reconstruction.
- Add `parse_lossless` while keeping `parse` as the AST-only fast path.
- Add parser error recovery and collected errors.
- Guarantee `groovylint-syntax` has no dependency on rules, config, analysis,
  reporting, or CLI.
- Add round-trip, comment-preservation, Unicode, CRLF, and fuzz tests.
- Add AST-only and CST parse benchmarks.

Design: [`docs/SYNTAX.md`](docs/SYNTAX.md).

Exit criteria:

- Every parseable corpus file round-trips exactly through the CST.
- Comments and shebangs are never discarded by the lossless path.
- AST-only parse performance stays within the existing budget.
- The formatter can be built later in a separate crate using only syntax APIs.

### M3 — Safe autofix (0.5, 2–3 weeks)

Implement the edit engine and a conservative first set of fixes. This can begin
with token-level fixes in parallel with M2, but it should not ship before
comment-preservation tests exist.

- Add `TextEdit`, `Fix`, `FixSafety`, and `Fixability`.
- Extend diagnostics and JSON output with fix metadata.
- Implement selection, overlap rejection, atomic writes, reparse, re-lint, and
  bounded fixpoint iteration.
- Add `--fix`, `--fix --dry-run`, and `--fix --unsafe`.
- Add explicit Gradle fix tasks; `check` stays read-only.
- Ship safe fixes for a small set of local rules first:
  - `UnnecessarySemicolon`;
  - `TrailingWhitespace`;
  - `UnusedImport` (after trivia handling);
  - `UnnecessaryPublicModifier`;
  - unambiguous spacing rules.
- Add suggestion-only fixes for rules where semantics are context-dependent.

Design: [`docs/AUTOFIX.md`](docs/AUTOFIX.md).

Exit criteria:

- A fixed file always reparses.
- Safe fixes do not change comments, shebangs, or unrelated formatting.
- Fix-then-lint reaches a fixed point or stops deterministically.
- No rule writes files directly.
- `check` never mutates source.

### M4 — Project graph and ArchUnit-like rules (0.6, in progress)

**Status: prototype implemented.** A FileFacts/ProjectIndex/dependency-graph
prototype, `FactPlan`, fused fact collection in the existing AST traversal, and
`groovylint arch` exist; see
[`docs/ARCH-IMPLEMENTATION.md`](docs/ARCH-IMPLEMENTATION.md). Java sources,
baseline, slices, and the FactPlan optimization remain pending. The rule model (target type × selector × constraint, named
targets, module visibility, quantifiers) is in
[`docs/ARCH-RULE-MODEL.md`](docs/ARCH-RULE-MODEL.md); rule families, source-vs-bytecode
and phasing are in [`docs/ARCHITECTURE-RULES.md`](docs/ARCHITECTURE-RULES.md). Both are
derived from a real project's ArchUnit catalog. Baseline and debt-ratchet design:
[`docs/BASELINE.md`](docs/BASELINE.md). Unified one-command analysis design:
[`docs/UNIFIED-ANALYSIS.md`](docs/UNIFIED-ANALYSIS.md).

Deliver the dependency graph and architecture rules.

Components:

1. `FileFacts` extraction:
   - package/imports;
   - class/interface/trait/enum names;
   - extends/implements;
   - field/parameter/return/local types;
   - annotations;
   - `new` and class literals;
   - method/static call references;
   - declaration and reference spans.
2. Name resolution:
   - explicit fully-qualified names;
   - imports, aliases, wildcard imports, static imports;
   - same package and `java.lang`;
   - project class index;
   - unresolved external references retained as symbolic names.
3. `ProjectIndex` and `DependencyGraph`.
4. Project rule execution after all files are parsed.
5. Configuration model and DSL: see [`docs/ARCH-RULE-MODEL.md`](docs/ARCH-RULE-MODEL.md).
6. Diagnostics at the exact dependency site, with fallback to the declaration.

Initial rule types:

- `module-dependency`: forbid, require, or allow-only.
- `package-dependency`: forbid, require, or allow-only.
- `class-dependency`: forbid or allow-only.
- `class-in-package`: classes matching a pattern must reside in a package.
- `layers`: a higher layer may depend only on allowed lower layers.
- `slices`: package/class slices may not create forbidden cycles.

Design summary: section 5 below.

Exit criteria:

- Graph built once per project and reused.
- A 10k-class synthetic project builds its graph in a reasonable time.
- Rules report module/package/class violations with precise source locations.
- Graph and rule output are deterministic under parallel parsing.
- No false dependency edges from comments, strings, or unused imports unless a
  rule explicitly asks for imports.

### M4.1 — Unified analysis and debt baseline (in progress)

**Status: prototype implemented.** Baseline phase 1 and the unified `analyze`
command are live; compatibility-wrapper migration, `baseline accept/move`, CI wiring,
and benchmarks remain. The two designs are
[`docs/UNIFIED-ANALYSIS.md`](UNIFIED-ANALYSIS.md) and
[`docs/BASELINE.md`](BASELINE.md). They are one workstream because the unified
run needs one baseline filter and one exit code.

Baseline tasks:

- [x] Add the JSONL baseline model: stable fingerprints, `count`, deterministic
  sorting, project-relative paths.
- [x] Add fingerprint providers for lint, arch, and nullness findings; line and
  column are never part of the key.
- [x] Implement `check --baseline`, then `arch --baseline` and
  `nullcheck --baseline`; filter matched findings and report
  matched/new/stale counts.
- [x] Add `baseline init`, `baseline update`, and `baseline verify`.
  `update` may remove entries or lower counts but may never add a fingerprint.
- [x] Make stale entries fail the normal run; a dormant entry must not be able to
  hide a reintroduced finding.
- [x] Add CI ratchet: `baseline verify --against <base-ref>` rejects added
  fingerprints and increased counts.
- [ ] Add adoption and refactoring documentation (`baseline accept`, `move`,
  initial-adoption PR). Phase 1 already documents init/update/verify.

Unified-run tasks:

- [x] Add an internal `AnalysisRequest` selecting rules, arch, nullness,
  baseline, paths, changed-files mode, format, and threads.
- [x] Add `groovylint analyze`; require explicit analyzer selection rather than
  silently enabling the basic ruleset.
- [x] Make discovery, file read, and parse happen once per file; reuse the parsed
  AST for rules/facts and nullness.
- [x] Keep rules + `FileFacts` on the existing fused traversal; build the project
  index once after all files.
- [x] Reimplement `check`, `arch`, and `nullcheck` as compatibility wrappers over
  the same pipeline.
- [x] Merge diagnostics from all analyzers, apply baseline once, sort
  deterministically, and emit one report and exit code.
- [x] Define changed-files semantics: build a full `FileSymbols` index (modules,
  classes, roles), collect full reference edges only for changed sources, and
  build `Project` with `from_parts`; reports are filtered to the selected files.
- [x] Add a persistent symbol/reference cache (`--cache-dir`, `facts-v3.json`)
  with changed-file reuse, a complete cached graph, build-file invalidation,
  size/mtime validation, pruning, and cache statistics.
- [ ] Add cache stats/eviction, explicit local/global rule classification with
  skipped-rule warnings, and full-check triggers for all module metadata changes.
  A cold run still parses every file.
- [x] Add combined output tests: identical findings to separate runs and baseline
  integration.
- [ ] Add an explicit one-parse and deterministic-thread-count test.
- [ ] Benchmark three separate runs against one `analyze` run (cold, warm,
  large/small files).

Exit criteria:

- [x] One command can run rules, arch, and nullness over one discovery/read/parse.
- [x] Combined output is equivalent to the three independent commands.
- [x] A baseline suppresses only accepted findings; new findings and stale
  entries fail.
- [x] `baseline verify` rejects any committed baseline growth.
- [ ] A benchmark shows a measurable reduction in wall time and parse count.

### M4.2 — Unified configuration for every analyzer (in progress)

**Status: phase A+B implemented.** `groovylint.toml` selects rules (with
per-rule severity and properties), project-wide rule settings, architecture and
nullness in one file; CodeNarc XML rulesets are imported into the same model and
a standalone `architecture.toml` is still accepted. `check`, `arch` and
`analyze` resolve their analyzers from flags plus the configuration. Reference:
[`docs/CONFIGURATION.md`](docs/CONFIGURATION.md).

Tasks:

- [x] Add the resolved configuration model (`RuleSelection`, `ProjectSettings`,
  `NullcheckSettings`, architecture, baseline) and the native TOML reader.
- [x] Import CodeNarc XML rulesets into the same model instead of driving a
  second execution path; keep a standalone `architecture.toml` readable.
- [x] Support canonical rule ids and CodeNarc class ids, per-rule severity
  overrides and `"off"`.
- [x] Make `check`, `arch` and `analyze` resolve their analyzers from flags plus
  the configuration, with ignored sections reported as notes.
- [ ] Make `nullcheck` read `[nullcheck]`; today only `analyze` consumes it.
- [x] Add `[rules] include` for merging native and XML rule sets, resolved
  relative to the including file with cycle detection and local-wins precedence.
- [x] Add `--project-root`, so a per-module Gradle task computes module ids and
  the project-wide index from the build root.
- [ ] Add configuration discovery: load `groovylint.toml` from the project root
  when `--config` is omitted, plus `extends` overlays.
- [ ] Deprecate `--rules` / `--arch-config` and the XML import with a warning
  (phase C), then document the migration path.
- [ ] Validate configured rule ids against the registry as errors in a CI mode;
  unknown ids are warnings while interactively.
- [ ] Cover the missing `analyze --config` combinations: rules + architecture +
  nullness in one run, and a baseline written from that run.

Exit criteria:

- One `groovylint.toml` drives every analyzer in a single `analyze` run.
- Legacy flags and XML rulesets produce identical output to their config
  equivalents.
- `check` on a configuration without `[rules]` fails with a message that names
  the file.
- A deprecated flag or format prints one warning and keeps working.

### M4.3 — Project-wide rule index (prototype implemented)

**Status: prototype implemented.** A declaration index (enum constants,
`@I18nText` producers and sinks) is built by a pre-pass before the lint pass and
handed to per-file rules through `FileContext::project`; `EnumLiteral` and
`I18nText` consume it. Reference: [`docs/PROJECT-RULES.md`](docs/PROJECT-RULES.md).

Tasks:

- [x] Build the index once, before the lint pass; skip files whose text cannot
  contribute (`enum`, `I18nText`) and record the module of every scanned file.
- [x] Keep project rules per-file: `Rule::project_index` declares the need, the
  engine unions the declarations, and the caller builds only those indexes.
- [x] Implement `EnumLiteral`: comparison shapes, code-shaped literals, and
  `[project.enums.visibility]` (`public_modules`, `shared_module_suffixes`,
  explicit `allow` relationships).
- [x] Implement `I18nText`: producer/sink contract, linear local-variable
  tracking, `strict` mode, raw parameter defaults.
- [ ] Feed the pre-pass from the fact cache (`--cache-dir`): reuse cached
  `FileSymbols` and parse only the files that declare a contract.
- [ ] Derive enum visibility from the architecture role dependency graph
  (`peer.shared`, `group:platform.shared`) instead of maintaining
  `[project.enums.visibility]` by hand; keep the explicit block as an override.
- [ ] `EnumLiteral`: index enum constructor values (`Y('Y')`), which needs the
  parser to retain the constant arguments; add receiver typing once §7.5
  tier 2 exists.
- [ ] `I18nText`: resolve property-form producers (`messages.message`), check
  producer bodies, and resolve overloads/varargs by receiver type.
- [ ] Measure false positives on a real corpus before deciding whether either
  rule belongs in the default ruleset.
- [x] Selective architecture universe for changed-files runs: path index,
  one-hop import closure, import-package expansion, and rule scopes
  (`local`/`edge`/`global`) with a note when global rules are skipped.
- [x] Reuse one project index across the Gradle per-module tasks: the plugin
  registers `groovylintIndex` on the root project and every module task passes
  `--project-index`, so the pre-pass runs once per build.
- [ ] The enum/i18n index itself is still project-wide; restrict it to the
  modules a run can see (same visibility rules as `[project.enums.visibility]`)
  to cut the once-per-build cost on very large repositories.
- [ ] Replace the 600 MB JSON fact cache with a compact format (or per-file
  shards) and let the project-index pre-pass read cached symbols; a full
  `facts-v7.json` for a 25k-file repository currently costs more to load than the
  pre-pass it would save.
- [x] Cross-file `MissingOverrideAnnotation`: the rule now uses the project type
  index (`ProjectIndexNeeds::TYPES`, FQN → resolved supertypes + method
  signatures). The index is built lazily from the selected files and their
  ancestors, so a changed-files run parses a few hundred files instead of the
  whole repository. It recovers the 14 violations CodeNarc reports per
  changed-file run on the integration corpus, and all 12 `CodeNarc` fixtures for
  the rule pass.

Architecture rule coverage decisions (2026-12-08, from the saas-service
integration):

- Implemented as declarative rules (file-local, no target facts): API security
  and scope annotations, legacy scope annotations, `*ClientImpl` / `*Application`
  / `*ServiceImpl` placement, domain service components, domain `@Transactional`,
  repository `query*` / `get*` / `load*` return shapes, domain/client enums
  implementing `BaseEnum`, `*RepositoryImpl` as `@Repository`, plus the module
  dependency rules.
- `liquibase` changelog policy: **implemented** in `groovylint-resources`
  (`[liquibase]` + `--resource`); the reference checker's per-module semantics are
  preserved for the cross-file checks.
- `resource` (unclosed resources): **not portable** — it needs a typed Groovy AST
  and a classpath (`@WillClose`, `discharge` whitelists, two-pass dataflow); it
  stays in the buildSrc checker.
- `infrastructureImplementationClassesImplementADomainContract`: **not needed**.
  The Groovy compiler already rejects an infrastructure class that does not
  implement a domain interface it declares.
- Deferred (need target facts, existential field predicates or annotation
  provenance): `applicationUseCasesCalledFromHttpCheckPermissions`,
  `adapterCallsApplicationThroughTransactionalMethods`,
  `mapStructConvertersUseTheSharedConfig` (MapStruct `@Mapper` vs MyBatis
  `@Mapper`), `persistenceModelsDeclareTheirTableAndTenant` (requires "at least
  one field with `@PrimaryKey`"), and
  `mybatisMapperParametersAreExplicitlyNamed` (requires `paramCount >= 2`).

Exit criteria:

- A changed-files run produces the same project-rule findings as a full run.
- The pre-pass costs at most one extra parse of the files that declare a
  contract, and no extra parse when the index is cached.
- No finding is produced for an enum or a producer the file cannot see.
- The index extent is reported so "0 findings" is distinguishable from "nothing
  indexed".

### M5 — CFG and nullness without annotations (0.7, design review)

**Status: in progress.** The N1/N2 core and the unified contract layer are
implemented: CFG/dataflow, guard/access-path refinement, annotation/DSL/built-in
contracts, Map/List/Optional models, and `groovylint nullcheck`. Generic
type-use annotations, package defaults, and full field-init diagnostics remain
pending. See [`docs/NULLCHECK.md`](docs/NULLCHECK.md).

Implement the analysis core and a separate `Nullness` rule pack.

Phase 5a: intraprocedural definite-null detection.

- CFG for methods, scripts, closures, branches, loops, try/catch/finally,
  return/throw/break/continue.
- Forward may/must analysis over a nullness lattice.
- Definite-null dereference diagnostics.
- Branch narrowing for `== null`, `!= null`, `instanceof`, truthiness, `assert`,
  early return/throw, `&&`/`||`, Elvis and safe navigation.
- Loop fixed points.
- No false positives by default: unresolved external calls are `Unknown`, not
  `MaybeNull`.

Phase 5b: interprocedural summaries.

- Method return-nullness summaries from all return statements.
- Parameter dereference requirements (a parameter dereferenced without a null
  guard is non-null at that point).
- Project call graph and summary fixpoint.
- Constructor/field initialization analysis for simple fields.
- Closure capture handling.
- Strict mode: report possible-null findings and contract violations.

Phase 5c: optional annotation/bytecode refinement.

- Honour `@Nullable`/`@NonNull` when present, but never require them.
- Optionally read Java/Groovy class-file annotations for external APIs later.
- Never claim soundness for dynamic dispatch, `method_missing`, metaclass
  changes, or unknown external libraries.

Exit criteria:

- A nullness fixture suite covers branches, loops, try/finally, closures,
  fields, returns, parameters, and external unknowns.
- Definite-null mode has a strict false-positive budget on real code.
- The checker is opt-in until precision is demonstrated.
- No crashes/timeouts on the benchmark corpora.

### M6 — Incremental analysis and caching (0.9, 3–5 weeks)

Add correctness-first incremental analysis and persistent caches after the rule,
syntax, architecture, and nullness semantics are stable.

- Per-rule file-result cache keyed by content, rule properties, parser version,
  analyzer version.
- File-facts cache for project rules.
- Project-graph rebuild from cached facts; then graph-delta optimization.
- CLI `--cache-dir`, `--no-cache`, `--cache-stats`, and `--changed-files`.
- Gradle report outputs, `@CacheableTask` where safe, and `InputChanges`-based
  incremental execution.
- Nullness summary invalidation via the reverse call graph (after M5).
- Cache corruption, eviction, and concurrency tests.
- Cold/warm/one-file-change/100-file-change benchmarks.

Design: [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md).

Exit criteria:

- Cached and uncached results are identical.
- One-file change does not re-lint the whole project.
- A ruleset/analyzer/parser change invalidates the right entries.
- No measurable regression on cold full scans.
- Cache stats are visible and actionable.

### M7 — Formatter and hardening (post-1.0, ongoing)

- Build `groovylint-format` as a separate crate depending only on
  `groovylint-syntax`.
- Add style configuration and a safe formatting CLI.
- Require CST round-trip, comment preservation, and idempotence tests.
- Continue real-corpus differential testing and performance tuning.
- Add more CodeNarc positive/negative fixtures.
- Tune architecture rule patterns and module source mapping.
- Tune nullness precision and performance.
- Revisit Windows/Intel macOS/Linux arm64 distribution.
- Consider LSP/auto-fix UI integration only after the core contracts are stable.

## 5. ArchUnit-like DSL proposal

Superseded in detail by [`docs/ARCHITECTURE-RULES.md`](docs/ARCHITECTURE-RULES.md);
the sketch below stays as the milestone's summary.

Canonical configuration should be declarative and usable from the CLI. TOML is
the current preference because the tool is Rust-native and the format is easy to
validate:

```toml
[architecture]
modules = { web = ["web/**"], service = ["service/**"], repository = ["repository/**"] }

[[architecture.rules]]
id = "web-must-not-use-repository"
type = "module-dependency"
from = "web"
to = "repository"
effect = "forbid"

[[architecture.rules]]
id = "service-layer"
type = "layers"
layers = ["web", "service", "repository"]
transitive = false

[[architecture.rules]]
id = "controllers-in-web"
type = "class-in-package"
classes = "com.acme..*Controller"
package = "com.acme.web.."
```

The Gradle plugin should expose a Groovy/Kotlin DSL facade that produces the
same model:

```groovy
groovylint {
    architecture {
        module('web') { includes 'web/**' }
        module('service') { includes 'service/**' }
        module('repository') { includes 'repository/**' }

        rule('web-must-not-use-repository') {
            module('web').mayNotDependOn(module('repository'))
        }
    }
}
```

Design constraints:

- The DSL is declarative; it does not execute arbitrary Groovy.
- Package/class patterns use ArchUnit-like `..` and `*` semantics.
- The same rule model is used by the CLI and Gradle.
- Start with source-level dependencies; bytecode-level exactness is a later
  decision, not an assumed feature.

## 6. Nullness design summary

Detailed proposal: [`docs/NULLCHECK.md`](docs/NULLCHECK.md). The target model is
Kotlin-like: declared `T` is non-null, `@Nullable T` is `T?`, and flow analysis
provides smart casts. Default-non-null is enabled per marked scope/config; a
conservative migration mode remains available.

Nullness lattice:

```text
Unreachable  <  Null / NonNull  <  MaybeNull  <  Unknown
```

- `Unreachable` is the data-flow bottom.
- `Null` and `NonNull` are precise.
- `MaybeNull` means at least one path can be null.
- `Unknown` means no usable information (external/dynamic); never warn by default.

Initial transfer rules:

- `null` -> `Null`; literals, `new`, collections, closures -> `NonNull`.
- variable read -> environment lookup.
- assignment -> right-hand value, with declared/annotation refinement.
- `== null` / `!= null` -> branch refinement.
- method call -> project summary or `Unknown` for external methods.
- ternary/Elvis -> join of both outcomes.
- safe navigation -> result `MaybeNull`, receiver not dereferenced unsafely.

Why annotations are optional but not sufficient to ignore:

- local data flow can prove many dereferences safe or unsafe;
- project method summaries can infer return nullness;
- external libraries and dynamic dispatch have no local proof;
- without annotations, the analyzer must choose conservative unknown handling;
- therefore the first release reports **definite null** only, with possible-null
  and contract checks in strict mode.

## 7. Testing and performance gates

Every milestone adds:

- positive and negative fixtures;
- differential tests against CodeNarc 4.0.0 where applicable;
- deterministic output tests for parallel runs;
- a benchmark on the pinned corpora;
- a regression budget for files/second and memory.

Syntax-specific tests:

- CST round-trip over parseable corpora;
- comment/shebang preservation;
- CRLF, Unicode, and byte-span tests;
- parser panic fuzzing;
- AST-only and CST benchmarks.

Autofix-specific tests:

- fix-then-parse and fix-then-lint;
- idempotence and conflict rejection;
- golden diffs;
- corpus dry-run must never produce invalid source.

Incremental/cache tests:

- cache-key invalidation for source, rule properties, ruleset, analyzer, parser,
  parser, and analyzer changes;
- deleted/renamed files and project-graph updates;
- corrupted entries and concurrent writers;
- cached versus uncached result equality.

Architecture-specific tests:

- synthetic graphs with known edges;
- cycles, layers, slices, wildcard imports, aliases, unresolved references;
- graph build determinism.

Nullness-specific tests:

- branch/loop/try-finally/closure/field/parameter fixtures;
- false-positive corpus and false-negative corpus;
- real-project smoke runs;
- no panics/timeouts.

## 7.4 Future rule candidates after CodeNarc

These are intentionally outside the current CodeNarc-completion goal:

- **Resource lifecycle analysis**: try-with-resources correctness, `Closeable` /
  `AutoCloseable` objects that are not closed, close in `finally`, and
  double-close detection. This needs CFG/data-flow work similar to nullness.
- **Conditional logging guards**: calls such as `log.debug("...")` that should be
  wrapped in `if (log.isDebugEnabled())`, plus parameterized logging checks.
- **ArchUnit-style architecture rules**: deferred pending the real-project
  feature survey.
- **Enum instead of string in business objects**: adapter-layer DTOs may carry
  `String` codes, but `application`/`domain` fields should hold the enum and
  convert at the boundary. This is the type-level successor of `EnumLiteral`:
  it needs cross-module field types (§7.5 tier 2) and layer targets, and it
  changes data objects when it fires, so it waits until the comparison-level
  check has a measured false-positive rate on a real corpus.

## 7.5 A Groovy type system, for the rules that need one

Measured against `fixtures/codenarc/` (see
[`docs/RULE-FIXTURES.md`](docs/RULE-FIXTURES.md)), a group of rules stays out of
reach because they need to know what a name *means*, not only where it is written:

| Rule | What it needs |
|---|---|
| `MissingOverrideAnnotation` | whether a method overrides a supertype method |
| `ImplementationAsType` | whether a declared type is an interface |
| `IllegalClassMember` | member names of a configured class |
| `JdbcConnectionReference`, `IllegalPackageReference` | the type a variable actually holds |
| `UnusedImport`, `UnnecessaryPackageReference` | what an import binds, and what shadows it |
| `CrapMetric` | cyclomatic complexity plus test coverage of the method |

Today those rules work on written names, which is why they over- and under-report
in the fixture corpus. Closing that gap means a tiered type model, cheapest first:

1. **Local inference** — literals, `new`, casts, declared types on fields, params,
   locals and returns. No classpath. Resolves most of the "what type is this
   variable" questions inside one file.
2. **Project index** — parse every Groovy source in the repository once, index
   declared types, their supertypes, members and static imports. Still no
   bytecode, but enough for `MissingOverrideAnnotation` and `ImplementationAsType`
   within the project. Implemented for `MissingOverrideAnnotation` as
   `ProjectIndexNeeds::TYPES`; `Object` methods and a few JDK interfaces are
   handled synthetically, and a library supertype ends the chain (no FNs are
   introduced for the callers that matter, but overrides of library methods stay
   invisible).
3. **Optional classpath** — accept a compile classpath (Gradle hands one over
   easily) and resolve library types by reading signatures from jars. This is the
   only tier that answers questions about Spring, JDK and third-party types.

Each tier must degrade to the previous one: a rule that cannot resolve a name
reports nothing rather than guessing, which keeps the "no new false positives"
promise. Nothing here is scheduled; it is the largest single piece of work left and
it should be designed before it is built.

## 7.6 XML sources: Liquibase and MyBatis

The Groovy analyser will not grow an XML parser inside its rule engine. Schema and SQL
constraints are a separate front end with its own facts and its own rules, for two
reasons: the files are not Groovy (no AST to share), and the constraints are about
structure the Groovy side never sees — a changeset's author, a column's tenant index, a
`<foreach>` that is doing a conditional's job.

What it has to cover, in the order the two ecosystems matter:

1. **Liquibase changesets.** A production project already enforces a set of these with
   its own ad-hoc tooling; migrating those rules is the first deliverable. Typical shape:
   every changeset declares an author and an id, `id` is unique per logical file, no
   destructive operation without a matching backup step, table and column names come from
   the naming conventions, tenant tables carry `tenant_code` first in unique indexes.
2. **MyBatis mappers.** The rules a source analyser cannot see: no `<if>`, `<choose>` or
   `<where>` deciding query shape, `<foreach>` only for `IN` lists, every parameter bound
   with `@Param`, explicit `tenant_code` on tenant tables, no dynamic `ORDER BY`.

Delivery shape follows §7.5's tiers: parse, build facts, evaluate the same
target × selector × constraint model. A mapper's XML and its Java/Groovy interface can be
joined later through the method name, which is the one place the two front ends should
meet.

## 7.7 Generalizing `RepositoryDelegation`

`RepositoryDelegation` (0.2.2) reports a method whose body is only parameter
assertions followed by one `return <repository>.<query>(...)`. It is useful on the
reference monorepo, but its defaults encode that project's conventions rather than
a general concept:

- class suffixes `Service` / `ServiceImpl`;
- a field whose declared type ends with `Repository`;
- guard calls to `SysParamAssert` / `ParamAssert`;
- query prefixes `load`, `get`, `find`, `query`, …

The same "thin wrapper" shape occurs with clients, gateways, DAOs and other
collaborators, and none of those names are universal. The rule should be
refactored before another project depends on it:

1. **Neutral defaults.** No class or repository naming in the default policy;
   everything project-specific lives in the configuration.
2. **Type, not name.** Resolve the receiver's declared type through the project
   type index and check it against a configured interface/base type (for example
   a repository marker), instead of a `*Repository` suffix.
3. **Body shape, not target kind.** Generalize to "method body is exactly one
   call, optionally preceded by validation" with the collaborator selector and
   allowed guards supplied by configuration.
4. **Keep it a hint.** The wrapper can be intentional (transaction boundary,
   permission check, interface contract); the finding stays advisory.

Status: implemented in 0.3.0 as the architecture `notDelegatesTo` constraint
(target language for the class/method selection, delegate matched by its resolved
type, four body shapes including assign-then-return). The old `RepositoryDelegation`
rule has been removed; `notDelegatesTo` is the only form.

## 7.8 Flow-sensitive `notReturnsNull`

`notReturnsNull` (0.4.0) only reads `MethodFact.returns` and matches
`ReturnKind::Null`, so it catches the literal:

```groovy
return null
```

It cannot see these, which are the same policy violation through a value:

```groovy
CustomerAssetPO po = load(CustomerAssetPO, id)
return po                         // maybe-null local

return mapper.find(...)           // callee may return null

return condition ? null : value   // one path is null
```

The goal is a policy check over **return paths**, not source spellings: if any
reachable `return` can be `Null` or `MaybeNull`, the method violates
`load* must not return null`.

### Proposed design

1. **Reuse the nullness engine**, not a second flow analysis:
   - intra-method CFG for locals, branches, loops, try/finally, ternaries and
     Elvis;
   - `@Nullable`/`@NonNull`/`@NullMarked` signatures at call boundaries, via the
     project-wide nullness index described in §6 / `docs/NULLCHECK.md`;
   - external/unknown calls follow the configured `unannotated` policy.
2. **Materialize the result as a method fact**: per return path, the span and
   `Nullness` (`Null`, `MaybeNull`, `NonNull`, `Unknown`), or a single
   conservative `return_nullness` when per-path facts are too heavy. The arch
   constraint then checks `Null | MaybeNull` instead of `ReturnKind::Null` and
   can point at the offending return.
3. **Decide the `Unknown` policy** explicitly: for a "load must not return null"
   rule, unknown external results should probably be reported in a strict mode
   and ignored in the migration mode; do not silently treat unknown as non-null.
4. **Decide the `@Nullable` interaction**: an explicit `@Nullable` on the method
   documents the null return but still violates a naming/API policy; the rule
   should report it rather than exempt it. This is different from nullcheck,
   which must accept `@Nullable` as a valid contract.
5. **Placement**: either extend the arch `notReturnsNull` constraint to consume
   the fact, or implement a policy rule in `groovylint-analysis`/`groovylint-rules`
   if making arch depend on nullness facts is too coupling-heavy. The arch target
   language is the better configuration surface; the fact should be produced
   once, not recomputed per rule.

### Tests / acceptance

- maybe-null local from a branch (`String x = null; if (c) x = "v"; return x`);
- maybe-null call result (`return nullableMethod()`);
- ternary/Elvis with a null arm;
- loop-carried maybe-null;
- try/finally path;
- non-null paths must not report;
- `@Nullable` method under the load policy;
- unknown external result under both policies;
- multiple returns: one finding per offending path (or one per method with
  evidence), with a stable span.

### Dependencies

- the annotated nullness profile and project-wide index (§6; not implemented);
- return-path spans in method facts (currently `returns` has no per-return span);
- agreement on the `Unknown` and `@Nullable` policies above.

Status: **partially implemented in 0.4.1**. The constraint now consumes the
analyzer's joined per-method return nullness: local branches, assignments,
ternaries, loops, try/finally, and same-file annotations/contracts are covered;
a literal `return null` remains the fallback when no summary is available.
Still pending: the project-wide annotated index (cross-file `@Nullable`),
per-return spans/evidence, and the explicit `Unknown`/`@Nullable` policy
decisions. Until then external calls without a contract are `Unknown` and are
not reported.

## 8. Non-goals and anti-goals

- Do not implement Grails, Jenkins, or Spock rules.
- Do not make the semantic AST carry comments/trivia or formatting policy.
- Do not make the CST the rule API.
- Do not implement autofix by reprinting the whole file.
- Do not chase 100% bytecode-level ArchUnit parity in the first graph release.
- Do not make nullness sound for dynamic Groovy or external libraries.
- Do not execute arbitrary Groovy in the analyzer process.
- Do not add custom-rule plugin mechanisms.
- Do not expose unstable Rust ABIs.
- Do not add LSP or formatter UI before the syntax and analysis APIs stabilize.
- Do not optimize before the differential and benchmark suites exist.
- Do not add remote/distributed caching before local cache correctness is proven.

## 9. Open decisions

1. Architecture config: TOML canonical, with Gradle DSL facade (current lean).
2. Should module mapping come from Gradle project metadata, path globs, or both?
3. Should architecture dependency extraction include unresolved external edges by
   default, or only resolvable project/source edges?
4. Nullness default for unannotated parameters/fields: `Unknown` (current lean)
   versus assumed non-null.
5. Whether to read JDK/classpath bytecode annotations in M5c or defer to 1.x.
6. CST implementation: `rowan` versus a small custom tree; decide after a
   prototype and memory/performance benchmark.
7. Autofix default: safe-only (current lean) versus opt-in unsafe-by-default.
8. Cache storage: sharded files first (current lean) versus SQLite after a
    benchmark.
9. Whether to cache serialized AST/CST, or only diagnostics/facts, after
    profiling parse cost.
10. Enum visibility: keep `[project.enums.visibility]` as the source of truth
    (current lean, because it works without an architecture configuration), or
    derive it from the arch role dependency graph and treat the block as an
    override?
11. Configuration discovery: explicit `--config` only (current lean for phase
    A+B), or auto-load `groovylint.toml` from the project root as well?
12. Should project rules join the default ruleset once their false-positive
    budget on a real corpus is known?
