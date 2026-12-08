# Unified analysis run

Status: **prototype implemented** (2026-12-04). `groovylint analyze` runs rules,
architecture, and nullness over one discovery/read/parse and applies one baseline.
The old commands are now compatibility wrappers over the same `AnalysisRequest`
pipeline. Tracked as M4.1 in [ROADMAP.md](../ROADMAP.md).

## 1. Problem

`check`, `arch`, and `nullcheck` currently each perform their own discovery,
read, and parse. A project that enables all three pays for:

- three tree walks and changed-file resolutions;
- three file reads;
- three parses of every Groovy file;
- three separate report/summary paths;
- three separate baseline filters once the baseline lands.

The rule engine and architecture fact collector already share one AST traversal
through `Engine::lint_with_facts`; the remaining duplication is at the command
level. A unified run should make the expensive work happen once while keeping the
analyzers independently selectable.

## 2. What “one pass” means

It is not possible or desirable to execute every analysis in one AST walk:

- lint rules and file-fact collection can share the rule traversal;
- nullness needs control-flow/data-flow work per method;
- architecture needs all file facts before it can build the project index and
  evaluate module/package/class constraints.

The practical target is **one command, one discovery, one read, one parse, then
analyzer-specific work over the shared parse**:

```text
paths / changed files
        │
        ▼
  discovery (once)
        │
        ▼
  read + parse (once per file)
        │
        ├── rules + FileFacts (existing fused traversal)
        ├── nullness analysis (CFG/dataflow per method, if enabled)
        │
        ▼
  collect FileFacts
        │
        ▼
  ProjectIndex + DependencyGraph (once)
        │
        ├── architecture evaluation
        │
        ▼
  baseline filter (once, all kinds)
        │
        ▼
  combined report + one exit code
```

`check`, `arch`, and `nullcheck` remain available as compatibility wrappers that
select one analyzer. The unified command runs all selected analyzers over the
same parse.

## 2.1 Rule-requested facts

Rules can opt into semantic facts without forcing every lint run to pay for
them. `Rule::facts()` returns an optional `FactPlan`; the engine unions the
plans of all configured rules with any plan requested by the caller, then runs
one `FactCollector` inside the shared AST traversal.

File rules receive the finished `FileFacts` through `FileContext::facts`.
AST and token rules do not receive facts, because the collector is finalized
after the traversal; they should stay on the AST/token APIs.

The first consumers are `MissingOverrideAnnotation`, which requests
`FactPlan::CLASSES | FactPlan::METHODS`, and the JDBC reference rules, which
request `CLASSES | IMPORTS | TYPE_REFS`. `MissingOverrideAnnotation` builds its
inheritance index from `ClassFact`/`MethodFact`; JDBC consumes `ImportFact` and
`ReferenceFact`. If no facts are supplied (for example in a direct rule test),
the missing-override rule keeps an AST fallback. Other rules can migrate
incrementally; plain lint runs without fact-requesting rules do not start the
collector.

Fact reference coverage now includes class literals, `instanceof`, qualified
names, catch types, closure parameters and script-level declarations. Imports
also carry `suppressed_rules`. `FactPlan::CONTAINERS` and
`FileFacts.collections` feed the shared `ContainerIndex`; `Indentation` is the
first container consumer. `FieldFact.initializer` carries a compact call shape
for initializer-driven rules; the multiple/logger-modifier/different-class
logger rules consume it. `LocalFact` and initializer-type facts drive
`NoJavaUtilDate`; declaration-type references also drive
`ImplementationAsType`. Because the serialized fact format changed, the
architecture cache version is now 7 (`facts-v7.json`).

## 3. CLI shape

Proposed primary command:

```bash
groovylint analyze \
  --rules codenarc.xml \
  --arch-config architecture.toml \
  --nullcheck \
  --baseline .groovylint/baseline.jsonl \
  .
```

Options should map to the existing analyzer options rather than inventing a
second configuration language:

| Unified option | Existing command |
|---|---|
| `--rules <FILE>` | `check --config` |
| `--arch-config <FILE>` | `arch --config` |
| `--nullcheck` | `nullcheck` |
| `--nullcheck-mode` | `nullcheck --mode` |
| `--contracts` | `nullcheck --contracts` |
| `--changed-*` | common changed-file flags |
| `--exclude` | common path filter |
| `--format` | common report format |
| `--threads` | common worker count |
| `--baseline` | common debt baseline |

At least one analyzer must be enabled. If `--rules` is omitted, the basic
ruleset is not silently enabled in `analyze`; explicit selection is required so
that adding an architecture config does not unexpectedly run CodeNarc rules.

Compatibility commands:

```text
groovylint check ...      -> analyze with rules only
groovylint arch ...       -> analyze with arch only
groovylint nullcheck ...  -> analyze with null only
```

Keeping the wrappers avoids breaking existing scripts and Gradle tasks.

## 4. Per-file pipeline

For each discovered file:

1. read the source once;
2. parse once;
3. if rules are enabled, call the rule engine with the requested `FactPlan`;
4. if nullness is enabled, run `nullcheck` on the same parsed AST and collect
   diagnostics;
5. retain the file facts and report data;
6. do not re-read or re-parse for a later analyzer.

When parsing fails, the `ParseError` diagnostic is emitted once and attached to
the file. Analyze-independent findings cannot be produced for that file, but the
run continues with the other files.

### Fact collection

- Rules-only run: `FactPlan` may be empty; the existing `Engine::lint` fast path
  remains.
- Rules + arch: `Engine::lint_with_facts` returns both diagnostics and facts in
  the existing single traversal.
- Arch-only: the existing fact-only mode is kept.
- Nullcheck does not need `FileFacts`, but it does need the AST; it reuses the
  parse.

## 5. Project-level phase

After all files are parsed:

1. construct `Project` from the collected facts;
2. evaluate architecture rules;
3. convert architecture findings into diagnostics;
4. merge per-file and project-level diagnostics;
5. apply one baseline filter;
6. sort by path, line, column, rule;
7. emit one report and one exit code.

Architecture findings that have no source span (unmodelled modules, missing
roles, configuration assertions) need a stable project location. They can be
reported against the project root or a synthetic project file with a stable
baseline key; they should not be silently attached to an unrelated source line.

## 6. Parallelism

Use one worker pool, not one pool per analyzer.

- The per-file stage is embarrassingly parallel: parse, rules, facts, and
  nullness all use the same `SourceFile` and parsed AST.
- The project stage is serial with respect to facts, but architecture evaluation
  can use the existing project indexes.
- Diagnostics are merged deterministically; output must be identical with
  `--threads 1` and `--threads N`.
- A single file's analyzer failure should not discard other files' results.
  Fatal configuration errors fail before the worker stage.

## 7. Configuration ownership

The three analyzers have different inputs and should keep separate sections:

```text
CodeNarc ruleset       -> rule selection/properties
architecture TOML      -> structure and architecture rules
nullcheck contracts    -> contracts, mode, marked-only, init check
```

A future root config can point to all three:

```toml
[analysis]
rules = "codenarc.xml"
architecture = "architecture.toml"
nullcheck = true
baseline = ".groovylint/baseline.jsonl"
```

This is a convenience layer, not a replacement for the existing files.

## 8. Diagnostics and baseline

Every diagnostic needs an analyzer kind so one baseline and one report can
contain all three:

```text
kind = lint | arch | null
```

The `rule`/`code` field remains the stable analyzer-level identifier. Baseline
filtering happens after the merge, so `baseline.jsonl` has exactly one matching
pass.

Exit code: 1 if any non-baselined finding exists; 0 otherwise. A parse error is a
normal finding and participates in the baseline like any other rule.

## 9. Changed-files semantics

`--changed-files` answers "which findings should be reported now". It is not the
same question as "which symbols are needed to decide whether a finding is valid".
Architecture rules need both, and the current implementation does not separate
them: it gives the selected (changed) files to `Project`, so target classes and
module topology can be missing.

### 9.1 Why a changed file alone is not enough

A changed source can be checked only if the analyser can resolve its targets.
For example:

```groovy
// policy/policy-api/.../PolicyApi.groovy
import com.acme.claim.domain.Claim

class PolicyApi {
    Claim forbidden
}
```

The changed file contains the dependency. It does not contain the fact that
`Claim` lives in `claim:claim-domain` rather than
`claim:claim-shared-models`. That mapping comes from the project symbol index,
which includes unchanged files.

The same applies to target predicates:

- `domain-class = { type = "class", in = "domain-module" }` needs the full set of
  domain classes, not only the changed ones;
- a class-name or annotation target may match an unchanged class;
- a class target may be referenced by a changed file but declared elsewhere.

### 9.2 Some architecture rules are global

These cannot be decided from one changed file, even when its own edges are
complete:

- `module-acyclic`: the changed file may close a cycle through unchanged files;
- `module-composition` / `children` / `counts`: a new or deleted module changes
  the module tree without changing any source file;
- structure group `require.roles`, role completeness, and cardinality;
- group-level rules that depend on all instances of a group.

A new `policy/policy-risk` module or a changed `build.gradle` can invalidate the
architecture without touching a single Groovy source file. Treat build/module
metadata changes as a trigger for a full architecture check.

### 9.3 Split the facts

The right model is:

```text
all files
  -> SymbolFacts: module, package, class, annotations, supertypes
  -> module tree and role ownership

changed files
  -> ReferenceFacts: imports, field/return/parameter types, new, casts
  -> outgoing edges from changed sources

all rules
  -> local edge rules use symbols + changed edges
  -> global rules need full edges or a previously cached full graph
```

`SymbolFacts` is not the same as "all reference edges". It is the minimum index
needed to answer "what is the target?" and "which module/role owns it?".
Full `FileFacts` for every file is only needed when a rule or cycle check needs
all edges.

### 9.4 Modes

Proposed modes, in increasing cost and correctness:

| Mode | Facts | Rules that can run | Use |
|---|---|---|---|
| `--report-changed-only` | full project facts/edges | all | correct, full graph, filter findings to changed files |
| `--changed-files` + full symbol index | all symbols, changed edges | local edge rules | fast PR feedback |
| `--changed-files` + no symbol index | changed files only | only rules that do not resolve targets | not sufficient for current architecture rules |

The safe default is `--report-changed-only`: build the complete graph, evaluate
all architecture rules, then suppress findings whose source file is unchanged.
That still gives the user "only changed files are reported" while preserving
global correctness.

The fast mode should be explicit, for example:

```text
--changed-files --changed-arch=local
```

and the CLI must state which global rules were skipped:

```text
note: changed-arch=local skipped 2 global rules: module-acyclic, module-composition
```

A local mode must not silently report "architecture clean" when global rules
could not run.

### 9.5 Rule classification

Local rules (candidate for changed-source mode):

- dependency rules evaluated on an edge whose source is in the changed set;
- target predicates when all target symbols resolve through `SymbolFacts`;
- placement rules where the changed file itself is the target.

Global rules (require full edges/topology):

- `acyclic`;
- `children`, `counts`, composition;
- structure role completeness and cardinality;
- any rule whose semantics is "no path anywhere in the project".

The classification belongs in the rule metadata, not in ad-hoc CLI checks, so a
new rule cannot accidentally run in a mode where its inputs are incomplete.

### 9.6 Current status and implementation order

Changed architecture runs a **selective universe**: the changed files plus the
files they reference one hop out (imports resolved through a path-only source
index; wildcard imports expand to the imported package's directory). Only the
selected files contribute reference edges, so `Project::from_parts` receives a
partial graph. Rules that need the whole graph (`acyclic`, `children`, `counts`,
structure groups) are declared `scope = "global"` and skipped in changed mode with
a note; a configuration with structure groups still falls back to the full symbol
universe, because structure roles are assigned across all modules.

A fact cache is now available with `--cache-dir`. A cold run writes
`facts-v3.json`; a later changed run parses only selected files and reuses cached
`FileSymbols` and `FileReferences` for the rest, so the project graph stays
complete. Build-file changes bypass the cache. Entries carry size/mtime stamps,
stale entries are pruned, and the CLI reports hit/miss/invalidated counts.
Local/global rule metadata remains pending.

Implementation order:

1. separate `SymbolFacts` from reference facts in `FileFacts`/`FactPlan`;
2. add an all-files symbol pass and a changed-files reference pass;
3. build `ProjectIndex` from all symbols; build changed-source edges from changed
   references;
4. classify rules as local/global in registry metadata;
5. skip global rules with an explicit note in local mode, or run full graph when
   requested;
6. treat `build.gradle` / `settings.gradle` / module-tree changes as full-check
   triggers;
7. add tests for:
   - unchanged target class/module resolved from symbols;
   - changed source to unchanged target;
   - global cycle broken by unchanged files;
   - new module without source changes;
   - no silent pass when a global rule is skipped.

## 10. Compatibility and migration

1. Add the shared internal `AnalysisRequest` and per-file pipeline.
2. Implement `analyze` in terms of it.
3. Reimplement `check`, `arch`, and `nullcheck` as thin wrappers.
4. Keep output formats unchanged for each wrapper.
5. Add combined report tests and a golden test that all three analyzers see the
   same parse.
6. Measure cold and warm timings against the existing three-command sequence.

Expected saving:

- discovery/read/parse are removed from the second and third commands;
- the rules + facts traversal is already fused and stays fused;
- nullness and architecture work are still paid once, as they must be;
- the main win is proportional to parse cost and file count, not to rule count.

## 11. Open questions

- Should `analyze` be the new documented primary command, with the old commands
  kept only for compatibility? Recommendation: yes after one release of overlap.
- Should `--rules` default to the basic ruleset in `analyze`? Recommendation:
  no; explicit selection prevents accidental rule runs.
- Should changed-file mode use one changed set for all analyzers? Recommendation:
  yes for discovery/reporting, but architecture needs the full symbol index and,
  for global rules, the full edge graph. The recommended default is
  `--report-changed-only`; local fast mode must be explicit.
- Should nullness run before or after rules? It does not matter for correctness;
  schedule it with the per-file work so the parse is hot.
- Should a root `analysis.toml` be added now? Recommendation: defer until the
  unified CLI shape settles; keep the three existing config files authoritative.
