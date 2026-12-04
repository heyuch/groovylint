# Next steps — handoff

Working queue for the next development environment. Milestone-level plans live in
[ROADMAP.md](../ROADMAP.md); this file is only the concrete order, the file
anchors, and the decisions that must not be re-litigated.

Last updated after the `groovylint-semantics` extraction.

## Done recently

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

- [ ] `analyze` must build the arch project from the **full** file set; the
      changed set may only filter what is *reported*.
      Today `crates/groovylint-cli/src/lib.rs:271` applies the changed filter and
      `:331` builds `Project::new(&root, facts)` from those facts, so the graph is
      truncated: classes outside the changed set are missing and internal
      references degrade to external symbols.
      Acceptance: with the same ruleset, a file gets the same arch findings
      whether it is checked alone or as part of a full run.
- [ ] Update the stale paragraph in `docs/CHANGED-FILES.md` ("Not covered" says
      architecture rules ignore the filter — after unified analysis they no
      longer do; the graph is built from the filtered set).

## P0 — measurement before any caching work

- [ ] Profile a full run: how much of the 700–950 ms (24k files) is parse vs
      `FileFacts` collection. If facts are ~10%, per-file caching buys nothing.
- [ ] Benchmark three separate runs (`check`/`arch`/`nullcheck`) against one
      `analyze` run: cold/warm, large/small files. This is also an unchecked
      ROADMAP M4.1 item and needs the exit-criterion number.

## P1 — symbol/scope layer (SCOPE)

- [ ] Add scoped symbol facts to `groovylint-semantics`: declarations with span,
      references with read/write, shadowing, closure parameters and implicit
      `it`, import bindings.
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

- [ ] `AnnotationFact.qualified` is written back into facts while building the
      index (`crates/groovylint-arch/src/project.rs:193`). Facts must be a pure
      function of file content + module id, otherwise the same file has different
      facts depending on which subset was indexed. Split a `Resolution` layer
      (site → resolved FQN) out of the fact structs.
- [ ] `Project::new` indexes classes by bare FQN (`project.rs:57`), so same-named
      classes in different modules silently overwrite each other. Key by
      `(module, fqn)` or keep duplicates and disambiguate at query time.
- [ ] `MethodFact::id()` uses `owner#name/arity` (`crates/groovylint-semantics/src/facts.rs`),
      which collides for same-arity overloads. Add parameter types before any
      call-site facts rely on it.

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
- [ ] Tier 1 declaration index: a facts projection with only identity +
      declarations (`FactPlan` DECLARATIONS bits), complete over the project,
      used for name resolution. Tier 2 (full facts including references) stays
      restricted to reported files. Open question: can Tier 1 avoid building an
      AST at all? If not, it saves only the reference collection and the whole
      changed-files optimization is much smaller than assumed.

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
