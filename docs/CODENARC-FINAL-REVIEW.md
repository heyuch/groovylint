# CodeNarc fixture parity — final review

## Current status

| Metric | Count |
| --- | ---: |
| Matching cases | 2672 |
| Known differences | 144 |
| Blocked by our parser | 11 |
| Cases for rules we do not implement | 143 |
| Goal-start remaining cases | 371 |

The goal and the follow-up parser/semantic pass reduced the tracked differences from 371 to 155. All remaining cases
are recorded in `fixtures/codenarc/known-differences.tsv`; the ledger is
refreshed after every accepted batch.

## Architecture impact (2026-12-05)

The analyzer refactor moved per-file facts and CFG into `groovylint-semantics`,
split symbol/reference and cache identity work into `groovylint-arch`, and made
`groovylint-rules` depend on `groovylint-semantics` instead of `groovylint-arch`.

Effect on CodeNarc rules:

- Fixture result improved slightly to **2672 match / 144 known / 11
  parser-blocked**; the improvement is import suppression and complete
  type-reference facts, not a rule weakening.
- `cargo test --workspace --all-features` passes.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes.
- `Rule::facts()` now lets a rule request an opt-in `FactPlan`; the engine
  unions plans, collects `FileFacts` in the shared traversal, and exposes them
  to file rules through `FileContext.facts`.
- `MissingOverrideAnnotation` requests `CLASSES | METHODS` and builds its
  type/inheritance index from `FileFacts`, with an AST fallback only when no
  facts are present.
- JDBC reference rules request `CLASSES | IMPORTS | TYPE_REFS` and now use
  `FileFacts` imports/references. `ReferenceKind` gained class literals,
  `instanceof`, qualified names, catch types and closure parameter types; the
  collector also handles top-level methods and script-level references.
- `ImportFact` now carries `suppressed_rules`, so `@SuppressWarnings` before an
  import is applied by the engine.
- `FactPlan::CONTAINERS` and `FileFacts.collections` expose list/map spans;
  `ContainerIndex` now lives in `groovylint-semantics` and `Indentation` consumes
  it through `FileContext.facts`.
- `FieldFact.initializer` now carries the compact call shape of a field
  initializer. `MultipleLoggers`, `LoggerWithWrongModifiers` and
  `LoggerForDifferentClass` are FileRules consuming that shape from
  `ClassFact.fields`.
- `LocalFact` now records local/top-level declarations and their constructed
  initializer types; `FieldFact.initializer_type` does the same for fields.
  `NoJavaUtilDate` consumes these facts for declarations while retaining a
  small AST visitor for `Date.parse`/`Date.UTC` static calls.
- The fact cache format changed again; `CACHE_VERSION` moved to 7 and the cache
  file is now `facts-v7.json`.
- The first consumers are covered by engine-level tests proving that facts are
  collected without an external facts plan.
- AST/token rules still do not receive facts because the collector finishes
  after the shared AST traversal.

This is safe for parity and gives the semantics layer an opt-in path without
making fact collection mandatory. P1 is complete: the local `ContainerIndex`, logger, date and
`ImplementationAsType` migrations are done. `ImplementationAsType` consumes
declaration type references from `FileFacts`; its six harvested `$badType`
fixtures were repaired in the harvester to use a representative real type.

## Remaining differences by kind

| Kind | Count | Meaning |
| --- | ---: | --- |
| `missed` | 57 | CodeNarc reports; we do not |
| `false-positive` | 47 | We report; CodeNarc allows |
| `other-line` | 29 | Both report, line attribution differs |
| `ours-parser` | 11 | Parser rejects the fixture syntax |

## Largest remaining rules

| Rule | Cases | Primary cause |
| --- | ---: | --- |
| `Indentation` | 8 | remaining state-machine/suppression edge cases |
| `ClosureAsLastMethodParameter` | 4 | closure/call-shape analysis |
| `IfStatementCouldBeTernary` | 4 | block/line attribution and safe rewrite checks |
| `InconsistentPropertySynchronization` | 4 | field/accessor synchronization analysis |
| `SpaceAroundOperator` | 4 | internally inconsistent fixtures + remaining parser cases |
| `CrapMetric` | 3 | metrics engine + dependency data |
| `ExplicitCallToPutAtMethod` | 3 | call-shape and line attribution |
| `UnnecessaryNullCheck` | 3 | one dataflow false positive, two comment-only fixtures |
| `ClassSize` / `MethodSize` | 4 | malformed unterminated-string fixtures |
| `NoScriptBindings` | 2 | binding/scope model |
| `DuplicateMapLiteral` | 2 | duplicate-span reporting |
| `JdbcConnectionReference` / `JdbcResultSetReference` | 4 | remaining import-parser fixtures |

## Mechanism / phase status

| Phase | Status | Summary |
| --- | --- | --- |
| 1. Trivia / formatting | partial | brace spacing, `SpaceAroundOperator`, `TrailingComma`, blank-line/import checks largely done; `Indentation`, comment-delimiter and some blank-line rules remain |
| 2. Semantic type index | partial | `MissingOverrideAnnotation` now uses the project type index (with the file as fallback); `ImplementationAsType` fixtures are placeholder-only |
| 3. Scope / binding | complete | unused variable/import/parameter/private-member rules now use scope-aware analysis |
| 4. Control / dataflow | partial | unnecessary if/object references/comparison/safe-navigation/catch improved; null-check, ternary and several flow-sensitive rules remain |
| 5. Parser / AST completeness | partial | only 12 parse failures remain; AST gaps around GString interpolation, annotation/named arguments and some parent context remain |
| 6. Rule configuration | partial | `NoDef`, `IllegalClassMember`, naming patterns, JUnit, logger modifiers and public-method ignores improved; several configuration-driven rules remain |
| 7. Javadoc / comments | partial | all empty/missing Javadoc tag cases and `ClassJavadoc` pass; comment-delimiter spacing remains |
| 8. Metrics / external data | partial | `ParameterCount` now ignores `@Override`; `CrapMetric`, class/method size and dependency-sensitive metrics still need a separate engine |

## Why the rest remains

### Parser gaps (12)

| Reason | Count |
| --- | ---: |
| unterminated string literal | 4 |
| `expected ']', found end of file` | 2 |
| `expected expression, found '}'` | 1 |
| `expected '}', found end of file` | 1 |
| `expected expression, found '->'` | 1 |
| `expected expression, found ':'` | 1 |
| `expected '(', found identifier` | 1 |
| `expected identifier, found '('` | 1 |

The remaining failures are mostly malformed fixtures, switch/closure edge
syntax, and one destructuring/typed-name case. The large parser categories
(destructuring, closure arrows, map colons, `var`/modifier declarations,
annotations before imports, try resources, empty statements) are fixed.

### AST representation gaps

- GString interpolation expressions are not in the AST, blocking
  `UnnecessaryToString`, `UnnecessaryPackageReference/002` and
  `IllegalPackageReference/002`.
- Annotation arguments remain raw text, blocking `TrailingComma/009`.
- Named method arguments are not represented as `Map`, blocking
  `TrailingComma/019`.
- Anonymous class bodies are not first-class class nodes. The blank-line rules
  now inspect `New` bodies directly, but switch-case body blank lines still
  lack a Block node.
- `ContainerIndex` (now in `groovylint-semantics`) supplies list/map spans for
  `Indentation` through `FileFacts`; a full ancestor index is still needed for
  the remaining collection-parent rules.

### Semantic / type-index gaps

- `MissingOverrideAnnotation` resolves superclasses, interfaces, nested classes
  and anonymous classes through a file-level `TypeIndex` built from `FileFacts`.
- JDBC reference rules consume `ImportFact` and `ReferenceFact`; the duplicate
  local type-reference walker is removed from their path.
- Logger rules consume `FieldFact.initializer`; their AST/ClassStack setup was
  replaced by FileFacts class/field traversal.
- `NoJavaUtilDate` consumes `LocalFact` and `FieldFact` declaration/initializer
  facts; only its static-call check still walks the AST.
- `ImplementationAsType` is a FileRule consuming declaration-type
  `ReferenceFact`s (`FieldType`, `ReturnType`, `ParamType`, `LocalType`,
  `ClosureParam`). The harvester now substitutes the unexpanded `$badType`
  loop placeholder with `ArrayList`, matching CodeNarc's real test data.
- Logger/JDBC/date rules are still partly name-based rather than resolved
  against imports and inheritance.
- Several rules need field/accessor ordering and synchronization information.

### Metrics / external data

- `ParameterCount` now skips overridden methods; `ClassSize` and `MethodSize`
  fixtures are still parser-blocked.
- `CrapMetric` needs cyclomatic complexity plus test coverage/dependency data.
- `ClassSize`, `MethodSize`, `MethodCount`, `ParameterCount` variants need
  configured metric models rather than per-rule ad hoc counting.

### Malformed or comment-only fixtures

- `DuplicateNumberLiteral/002` expects line `123`, the literal value, rather
  than a source line.
- `UnnecessaryNullCheck/009` and `/010` contain only comments but expect a
  violation.
- `TrailingWhitespace/004` and `/005` contain one physical line but expect
  several line numbers.

## Follow-up pass: parser, container and semantic indexes

Completed in this pass:

- Parser: annotations before package/import, typed destructuring, closure and
  lambda arrows/defaults, `def`/`var` params, try resources, empty statements,
  `var` as identifier, modifier-only fields, switch arrows, chained calls,
  `as` casts over newlines and `?=`. Parser-blocked cases went from 55 to 12.
- `ContainerIndex` for list/map spans; `Indentation` now skips Javadoc/comment
  lines, collection continuation lines and closing braces.
- `TypeIndex` for file-level inheritance/interfaces/method signatures;
  `MissingOverrideAnnotation` now handles superclasses, interfaces, nested
  classes and anonymous classes.
- Anonymous class body handling for `ClassStartsWithBlankLine` and
  `ClassEndsWithBlankLine`.

Resolved by P1:

- `ImplementationAsType` consumes declaration-type facts; the harvester repair
  turns `$badType` into `ArrayList`, matching CodeNarc's real test data.

Still failed or reverted:

- `TrailingComma/009` and `/019` still need annotation/named-argument AST.
- `UnnecessaryNullCheck` argument-reuse suppression was reverted.
- `UnnecessaryFinalOnPrivateMethod` line-prefix recovery was reverted: the
  parser turns `private final method()` into a call/closure.
- `UnnecessaryDefInMethodDeclaration/013` still cannot see `strictfp`.

## Recommended next work

1. Finish the last 11 parser cases where the fixture is valid Groovy; leave the
   malformed fixtures documented rather than special-casing them.
2. Extend `ContainerIndex`/add an ancestor index for switch-case and
   collection-parent rules; finish `Indentation` and the two block blank-line
   cases.
3. Extend semantic resolution to any remaining rule-specific import/type
   queries; P1's planned consumers are migrated.
4. Finish metrics (`CrapMetric`, class/method size) as a separate engine.
5. Treat the 143 out-of-scope rules separately; do not weaken rule behavior just
   to match a fixture.

## Verification

Accepted batches were checked with:

```bash
cargo test -p groovylint-syntax -p groovylint-rules
cargo clippy -p groovylint-syntax -p groovylint-rules --all-targets --all-features -- -D warnings
python3 benchmarks/refresh_known_differences.py
```

Full workspace verification now passes:

```bash
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```
