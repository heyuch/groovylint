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

## 9. Compatibility and migration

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

## 10. Open questions

- Should `analyze` be the new documented primary command, with the old commands
  kept only for compatibility? Recommendation: yes after one release of overlap.
- Should `--rules` default to the basic ruleset in `analyze`? Recommendation:
  no; explicit selection prevents accidental rule runs.
- Should changed-file mode use one changed set for all analyzers? Recommendation:
  yes by default; architecture may need the whole project for the graph even
  when only reporting changed files. The graph must be built from all facts, then
  findings can be filtered to changed files. This is a separate
  `--report-changed-only` decision, not a discovery optimization.
- Should nullness run before or after rules? It does not matter for correctness;
  schedule it with the per-file work so the parse is hot.
- Should a root `analysis.toml` be added now? Recommendation: defer until the
  unified CLI shape settles; keep the three existing config files authoritative.
