# Baseline and debt ratchet

Status: **phase 1 prototype implemented** (2026-12-04). Tracked as M4.1 in
[ROADMAP.md](../ROADMAP.md). The JSONL model, count matching, `--baseline` filtering,
`baseline init/update/verify`, and the arch/lint/null kind split exist. `baseline
accept/move`, the CI workflow wiring, and stable lint owner keys remain pending. This
document defines the target semantics.

## 1. Goals

A baseline must let a project adopt the analyser without fixing every legacy
finding first, while keeping the gate useful afterwards:

1. accepted legacy findings do not fail a normal run;
2. a finding that is not in the baseline fails;
3. the baseline cannot grow: a new fingerprint or an increased count is rejected;
4. moving code or formatting it does not invalidate the baseline;
5. fixing a finding can only reduce the debt, never freeze a dormant entry that
   would hide the same finding if it came back.

The existing `--changed-baseline` option is unrelated: it is a git ref for the
changed-files filter. The debt baseline uses `--baseline` and must not reuse that
name.

## 2. File format

One sorted JSONL file per project:

```text
.groovylint/baseline.jsonl
```

Each line is a self-contained JSON object. A version field makes a future format
change explicit.

```json
{"version":1,"kind":"lint","rule":"UnusedImport","path":"policy/policy-api/src/main/groovy/com/acme/policy/api/PolicyApi.groovy","site":"PolicyApi","detail":"Claim","count":2}
{"version":1,"kind":"arch","rule":"structure:biz","source_module":"policy:policy-api","target_module":"claim:claim-domain","count":1}
{"version":1,"kind":"null","code":"NullDereference","path":"policy/policy-domain/src/main/groovy/com/acme/policy/domain/Policy.groovy","method":"Policy#run","region":"this.claim","count":1}
```

Rules:

- paths are project-relative, POSIX separators, no absolute paths;
- line and column are **not** part of the key;
- `count` is the number of occurrences for this key;
- records are sorted deterministically;
- one file contains all analyzers, distinguished by `kind`;
- no wildcards, regexes, or rule-wide exemptions are allowed in the baseline.

A rule-wide `exclude` list is still useful for an intentional exception that is
part of the architecture itself, but it should not be used as a substitute for
the debt baseline: an exclusion pattern can silently suppress future findings.

## 3. Fingerprints

### 3.1 Lint rules

The target key is:

```text
kind + rule + relative path + owner + detail
```

- `owner` is the stable declaration: class, method, or field;
- `detail` is the rule's semantic subject (import name, parameter name, etc.);
- no line or column.

The first implementation can fall back to `rule + path + normalized message`
until `Diagnostic` carries an explicit `baseline_key`/`detail` provided by the
rule. The fallback is deliberately temporary because a message change would
invalidate the entry.

### 3.2 Architecture rules

Dependency findings use the module pair:

```text
kind + rule + source_module + target_module
```

This survives source-line, class, and file moves inside the same modules. A
second dependency between the same module pair increases `count`; a new edge
beyond the accepted count fails.

Structural findings that have no code site use the module id:

```text
kind + rule + module
```

Examples: an unmodelled module, a missing required role, or a cardinality
violation.

### 3.3 Nullness

Use:

```text
kind + code + relative path + method signature + access path
```

This survives statement insertion and movement inside a method. The diagnostic
code and access path distinguish two null dereferences in the same method.

### 3.4 Duplicates

A baseline key is not necessarily unique per run. `count` handles duplicates:

- accepted count 2, current count 2: both accepted;
- accepted count 2, current count 3: the third is a new finding;
- accepted count 2, current count 1: accepted, and `baseline update` lowers it;
- accepted count 2, current count 0: stale; it must be removed before it can hide
  a reintroduced finding.

## 4. CLI

All analysis commands accept the same option:

```bash
groovylint check --baseline .groovylint/baseline.jsonl .
groovylint arch --config architecture.toml --baseline .groovylint/baseline.jsonl .
groovylint nullcheck --baseline .groovylint/baseline.jsonl .
```

Baseline management is one command family:

```bash
# Initial adoption. The only operation allowed to populate an empty baseline.
groovylint baseline init --baseline .groovylint/baseline.jsonl

# Remove stale entries and lower counts. Never adds a fingerprint.
groovylint baseline update --baseline .groovylint/baseline.jsonl

# CI ratchet: reject added fingerprints or increased counts relative to a ref.
groovylint baseline verify --against origin/main \
  --baseline .groovylint/baseline.jsonl

# Optional explicit exception, reviewable as a baseline diff.
groovylint baseline accept --baseline .groovylint/baseline.jsonl \
  --fingerprint '...' --reason 'LEGACY-123: migration pending'
```

Normal runs never write the baseline. `baseline init`, `baseline update`,
`baseline accept`, and `baseline move` are the only writers.

## 5. Matching and exit behaviour

For each finding the CLI computes a fingerprint. If the baseline contains the
same fingerprint and the occurrence ordinal is within `count`, the finding is
filtered and counted as `baselined`. Otherwise it is new and reported.

Default exit codes:

| Situation | Exit |
|---|---:|
| no findings, no new debt | 0 |
| new finding, or count above baseline | 1 |
| stale baseline entry | 1, with "run baseline update" |
| baseline parse/version error | 2 |
| `baseline update` would add a fingerprint | 2 |

Stale entries fail the normal run deliberately. Keeping a stale entry would let
a fixed violation be reintroduced without a finding. The repair is a one-line
baseline update, not a new exemption.

Text and JSON output should include a baseline summary:

```json
{
  "baseline": {
    "matched": 42,
    "new": 1,
    "stale": 0,
    "accepted": 42
  }
}
```

`--show-baselined` renders filtered findings for audit; it does not change the
exit code. `--baseline-stats` prints only the summary.

In changed-files mode, stale accounting is scoped to the changed files. Baseline
entries for unchanged files are not evaluated and therefore are not stale. This
is what lets a large legacy baseline coexist with a changed-only gate.

## 6. CI ratchet

A normal PR runs all enabled analyzers with the baseline, then verifies the
baseline file against the target branch:

```bash
groovylint check --baseline .groovylint/baseline.jsonl .
groovylint arch --config architecture.toml --baseline .groovylint/baseline.jsonl .
groovylint nullcheck --baseline .groovylint/baseline.jsonl .
groovylint baseline verify --against origin/main \
  --baseline .groovylint/baseline.jsonl
```

`verify` enforces:

```text
new_keys      ⊆ base_keys
new_count(k)  <= base_count(k)   for every k
```

Deleting a key or lowering a count passes. Adding a key or raising a count
fails. This is stricter than comparing totals: fixing one finding and adding a
different one still fails.

`baseline init` is allowed to create a baseline from empty only in the adoption
change. A repository that already has a baseline must use `baseline accept` for
an intentional increase, which produces a reviewable baseline diff.

## 7. Stale entries and refactoring

A stale entry is an accepted key with no current occurrence. It must be removed
before the next passing run.

Refactoring has two cases:

- line/format/method-internal moves: stable keys keep matching;
- file/class/module renames: the key changes. The old entry becomes stale and the
  new one is new.

For an intentional rename, provide:

```bash
groovylint baseline move \
  --from old-key --to new-key --reason 'rename around PolicyEndpoint'
```

`move` must preserve or reduce the count; it may not increase debt. Until `move`
exists, the explicit path is `baseline update` (to remove stale) plus
`baseline accept` (to add the renamed site) in one reviewed change.

## 8. Adoption playbook

1. Land `baseline init` on the current main branch as a standalone change.
2. Review the baseline counts by rule/module, not every line; the file is a debt
   ledger, not a ruleset.
3. Add the baseline and `baseline verify` to CI in the same change.
4. For each subsequent change, fix findings and run `baseline update`; the diff
   should only remove entries or lower counts.
5. A new accepted exception needs an explicit `baseline accept` with a reason,
   and code review must challenge it.

Recommended starting policy: one repository-wide `.groovylint/baseline.jsonl`.
Split it per business root only if independent team ownership becomes a real
problem; splitting changes the ratchet boundary and should be a deliberate
decision.

## 9. Implementation phases

1. **Data model and filtering**: JSONL reader/writer, fingerprint providers for
   lint/arch/null, count matching, new/stale summary, `check --baseline`.
2. **Management commands**: `baseline init`, `baseline update`, `baseline
   verify`; deterministic sorting; no implicit writes.
3. **Arch and null integration**: module-pair and null-method keys; shared
   baseline file.
4. **Ratchet and adoption**: CI verify, explicit accept/move, adoption docs.
5. **Stable lint keys**: add `baseline_key`/`detail` to `Diagnostic`, then
   replace the message fallback rule by rule.

## 10. Open questions

- Should the first release allow one baseline per analyzer, or one global file?
  Recommendation: one global file; `kind` distinguishes analyzers.
- Should `baseline accept` be forbidden in CI and allowed only through a
  reviewed label? Recommendation: allow the command, but forbid CI from running
  it; `verify` catches any increase in the committed file.
- Should stale entries fail immediately, or only after a grace period?
  Recommendation: fail immediately; dormant entries are a hiding mechanism.
- Should lint keys include the rule's configured properties? Recommendation:
  include a stable analyzer/rule version in the fingerprint only when a property
  changes the finding's semantic identity; otherwise property changes would
  churn the whole baseline.
