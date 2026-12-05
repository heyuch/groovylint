# Next steps — handoff

Working queue for the next development environment. Milestone-level plans live in
[ROADMAP.md](../ROADMAP.md); this file is only the concrete order, the file
anchors, and the decisions that must not be re-litigated.

Last updated after the `groovylint-semantics` extraction.

## Done recently

- Fact identity foundation: `ClassId`, duplicate-FQN-safe `Project.class_ids`,
  `FileSymbols` / `FileReferences`, `FactPlan::SYMBOLS` / `REFERENCES`,
  `Project::from_parts`, method parameter-type IDs, and changed-scoped baseline.
- Persistent fact cache (`--cache-dir`, `facts-v3.json`): a changed run reuses
  symbols and references for unchanged files, parses only changed files, and
  still builds a complete project graph. Build-file changes invalidate the cache.
- `crates/groovylint-semantics` added: `facts.rs` (from `groovylint-arch`) and
  `cfg.rs` (from `groovylint-analysis`). Dependency direction is now
  `core ← syntax ← semantics ← {analysis, arch} ← rules ← cli`;
  `groovylint-rules` no longer depends on `groovylint-arch`.
- `FactPlan` stays in semantics; the config-dependent part became
  `groovylint_arch::fact_plan(&ArchConfig)` in `crates/groovylint-arch/src/plan.rs`.
- Compat: `groovylint_arch::{facts, ClassFact, FileFacts, FactPlan, module_for,
  collect, …}` and `groovylint_analysis::cfg` are re-exports, so old import paths
  still compile.

Verify after any change here:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test -p groovylint-rules --test codenarc_fixtures
```

## P0 — correctness: architecture in changed-files mode

- [x] `analyze` builds the arch project from the **full** symbol set; the
      changed set selects full reference facts and report filtering. The project
      is assembled with `Project::from_parts(&root, symbols, references)`.
      Acceptance is covered by
      `crates/groovylint-cli/tests/analyze.rs::changed_files_architecture_uses_full_symbols_but_reports_only_changed`.
- [x] Update the changed-files documentation and add changed-scoped baseline
      accounting: baseline entries for unchanged files are not stale. See
      `changed_files_baseline_does_not_mark_unchanged_entries_stale` and
      [`docs/UNIFIED-ANALYSIS.md`](UNIFIED-ANALYSIS.md) §9.

## P0 — measurement before any caching work

- [ ] Profile a full run: how much of the 700–950 ms (24k files) is parse vs
      `FileFacts` collection. If facts are ~10%, per-file caching buys nothing.
- [ ] Benchmark the new changed+`--cache-dir` path against a cold changed run and
      the old full-symbol path.
- [ ] Benchmark three separate runs (`check`/`arch`/`nullcheck`) against one
      `analyze` run: cold/warm, large/small files. This is also an unchecked
      ROADMAP M4.1 item and needs the exit-criterion number.

## P1 — symbol/scope layer (SCOPE)

- [ ] Add scoped symbol facts to `groovylint-semantics`: declarations with span,
      references with read/write, shadowing, closure parameters and implicit
      `it`, import bindings. The file-level `FileSymbols`/`FileReferences`
      split exists; the scoped layer is still pending.
- [ ] Expose them to rules through `FileContext` (`crates/groovylint-rules/src/rule.rs:179`),
      which today carries only `source/script/tokens` — rules cannot see facts at
      all, not even their own file's.
- [ ] Delete the duplicate name walks in `crates/groovylint-rules/src/rules/unused.rs:173-232`
      (`collect_names`, `names_in_method`, `declared_class_names`) once the shared
      layer exists.
      Do **not** convert the `Unused*` family to liveness analysis: CodeNarc
      semantics are scope + read count, and liveness would report dead stores
      instead (that is `DeadCode`'s job). Any change here must keep
      `codenarc_fixtures` green.

## P1 — fact hygiene

- [~] `AnnotationFact.qualified` resolution is kept out of raw `FileFacts`:
      `Project` resolves it on its own view, and
      `raw_file_facts_are_not_mutated_by_project_resolution` covers the invariant.
      The resolved view still lives beside `ClassFact`; a first-class
      `ResolvedClassFact` is pending if callers need the separation explicitly.
- [x] `Project` keys all declarations by `(module, fqn)` (`class_ids` /
      `ClassId`), keeps a unique-FQN compatibility view, and exposes
      `ambiguous_classes` plus `class_by_id`. Class target nodes and method node
      IDs use the module-qualified key when an FQN is ambiguous; diagnostics use
      the correct source path.
- [x] `MethodFact::id()` includes written parameter types, and `parameter_types`
      is part of the fact. Same-arity overloads no longer collide.

## P2 — CONTROL layer (per-method CFG for rules)

- [ ] Build the CFG once per method in the engine at `NodeKind::Method`
      (`crates/groovylint-rules/src/rule.rs:232`) and pass it through a
      per-method context; `FileContext` is per-file and `Copy`, so it cannot hold
      it. `groovylint_semantics::cfg::build_method` already exists and is
      analysis-agnostic by design.
- [ ] Gate the cost: rules declare analysis needs the way they declare
      `NodeMask` interests, e.g. `AnalysisPlan { SCOPE, CONTROL, DATAFLOW }`;
      the engine builds the union once. Consider merging this with `FactPlan`
      into one "what this run needs" declaration.
- [ ] First consumer: `DeadCode`, or rework `UnnecessaryIfStatement`
      (`rules/unnecessary.rs:509-550` currently uses `index + 1 == len` as a
      stand-in for "the if is last in a value-returning block").
- [ ] Once CONTROL exists, `ReturnKind` in `facts.rs` (a shape snapshot that
      exists only to avoid control flow) should go away.

## P2 — DATAFLOW layer

- [ ] `crates/groovylint-analysis/src/dataflow.rs` is 6 lines: a generic
      `Lattice` + fixpoint driver was planned, never written. Extract it when
      `UnnecessaryNullCheck` and nullness both need fixture parity, so the
      abstraction is driven by two real instances instead of one.

## P2 — arch rule scopes and the declaration index

- [ ] Tag arch rules `PerEdge` vs `Global`. `NotDependOn`/`DependOnlyOn` are
      per-edge and can run on "complete declaration index + changed edges";
      `Acyclic`, `Counts`, `Exist`, `Children`, `class-in-package` quantify over
      the node universe (`crates/groovylint-arch/src/model.rs:320`) and are wrong
      on a partial graph — skip them explicitly with a warning, or run full.
- [x] Tier 1 declaration index foundation: `FileSymbols` / `FileReferences`,
      `FactPlan::SYMBOLS` / `REFERENCES`, and `Project::from_parts` exist.
      The persistent all-file symbol index/cache is still pending.
- [ ] Measure whether a declaration-only pass can avoid full AST parsing; until
      then it saves reference collection but still parses every file.
- [x] Persistent symbol/reference cache with changed-file reuse, a complete
      cached graph, build-file invalidation, size+mtime metadata validation,
      deterministic pruning, and cache hit/miss/invalidated statistics.
      Dependency-level invalidation is still pending.

## P3 — plugin / meta

- [ ] Feature descriptor registry so `arch.*` and `nullness.*` have stable rule
      ids, severities and baseline fingerprints in one list with the CodeNarc
      rules; execution keeps its phases (`analyze` already shares
      discovery/read/parse/baseline/report).

## Decided against — do not re-open without new evidence

- **Lazy/closure facts in changed-files mode** (`computeIfAbsent` per referenced
  type, work-stealing pool of "files to visit"). A written type name does not
  determine its declaring file in Groovy (several top-level classes per file,
  script files, `.java` sources, default package, generated sources), so the
  closure can silently turn internal edges into external ones; and results would
  depend on which files started the walk. Full declaration index is required for
  deterministic name resolution. Laziness belongs in the persistent cache (M6),
  not in a process-local map.
- **Pushing arch/nullness into `RuleInstanceImpl::{Ast,Token,File}`**: those are
  single-file, parse-time lifecycles. Arch needs the whole project afterwards;
  nullness needs a per-method CFG. Unifying the *contract* (ids, selection,
  baseline, reporting) is worth it; unifying the *executor* is not.
- **Rewriting the `Unused*` rules on top of dataflow** — see P1.
- **Embedding facts into AST nodes**: `groovylint-syntax` must not depend on
  semantic crates (M2 exit criterion), and a project index inside a borrowed AST
  node would put the index lifetime into every rule signature. Use the
  `FileContext` accessor instead.

## Notes

- `docs/local/` is gitignored. `docs/local/facts-and-changed-files.local.md`
  holds the longer reasoning behind the decisions above; it does **not** travel
  with a clone, which is why the conclusions are restated here.
- `crates/groovylint-arch` still depends on `groovylint-syntax` for
  `ast_kind` (`crates/groovylint-arch/src/eval.rs:1321`). Harmless; only worth
  moving if another consumer appears.
