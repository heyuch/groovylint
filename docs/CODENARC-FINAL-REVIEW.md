# CodeNarc fixture parity — final review

## Current status

| Metric | Count |
| --- | ---: |
| Matching cases | 2618 |
| Known differences | 198 |
| Blocked by our parser | 55 |
| Cases for rules we do not implement | 143 |
| Goal-start remaining cases | 371 |

The goal reduced the tracked differences from 371 to 198. All remaining cases
are recorded in `fixtures/codenarc/known-differences.tsv`; the ledger is
refreshed after every accepted batch.

## Remaining differences by kind

| Kind | Count | Meaning |
| --- | ---: | --- |
| `missed` | 66 | CodeNarc reports; we do not |
| `false-positive` | 47 | We report; CodeNarc allows |
| `other-line` | 30 | Both report, line attribution differs |
| `ours-parser` | 55 | Parser rejects the fixture syntax |

## Largest remaining rules

| Rule | Cases | Primary cause |
| --- | ---: | --- |
| `Indentation` | 16 | lacks a full indentation state machine and suppression-aware scopes |
| `ImplementationAsType` | 7 | needs semantic type/interface index |
| `MissingOverrideAnnotation` | 6 | needs inheritance/interface method index |
| `ClosureAsLastMethodParameter` | 4 | closure/call-shape analysis |
| `IfStatementCouldBeTernary` | 4 | block/line attribution and safe rewrite checks |
| `InconsistentPropertySynchronization` | 4 | field/accessor synchronization analysis |
| `SpaceAroundOperator` | 4 | two internally inconsistent fixtures + parser |
| `VariableName` | 4 | destructuring parser gap |
| `CrapMetric` | 3 | metrics engine + dependency data |
| `ExplicitCallToPutAtMethod` | 3 | call-shape and line attribution |
| `NoScriptBindings` | 3 | binding/scope model |
| `SpaceAfterOpeningBrace` | 3 | arrow/switch parser gaps |
| `SpaceAroundMapEntryColon` | 3 | map-colon parser gaps |
| `UnnecessaryDefInMethodDeclaration` | 3 | parser misclassifies declarations |
| `UnnecessaryDefInVariableDeclaration` | 3 | parser rejects modifiers |
| `UnnecessaryNullCheck` | 3 | one dataflow false positive, two comment-only fixtures |

## Mechanism / phase status

| Phase | Status | Summary |
| --- | --- | --- |
| 1. Trivia / formatting | partial | brace spacing, `SpaceAroundOperator`, `TrailingComma`, blank-line/import checks largely done; `Indentation`, comment-delimiter and some blank-line rules remain |
| 2. Semantic type index | partial | `NoJavaUtilDate`, JDBC references, package references, `OptionalCollectionReturnType`, getters, JDBC imports improved; `ImplementationAsType` and `MissingOverrideAnnotation` still need a real type/inheritance index |
| 3. Scope / binding | complete | unused variable/import/parameter/private-member rules now use scope-aware analysis |
| 4. Control / dataflow | partial | unnecessary if/object references/comparison/safe-navigation/catch improved; null-check, ternary and several flow-sensitive rules remain |
| 5. Parser / AST completeness | blocked mostly | 55 parse failures plus AST gaps around GString interpolation, annotation arguments, named arguments and parent context |
| 6. Rule configuration | partial | `NoDef`, `IllegalClassMember`, naming patterns, JUnit, logger modifiers and public-method ignores improved; several configuration-driven rules remain |
| 7. Javadoc / comments | partial | all empty/missing Javadoc tag cases and `ClassJavadoc` pass; comment-delimiter spacing remains |
| 8. Metrics / external data | partial | `ParameterCount` now ignores `@Override`; `CrapMetric`, class/method size and dependency-sensitive metrics still need a separate engine |

## Why the rest remains

### Parser gaps (55)

Grouped by parser message:

| Reason | Count |
| --- | ---: |
| `expected identifier, found '('` | 7 |
| unterminated string literal | 4 |
| `expected expression, found 'import'` | 4 |
| `expected identifier, found newline` | 4 |
| `expected ']', found ':'` | 3 |
| `expected expression, found '}'` | 3 |
| `expected expression, found ','` | 3 |
| `expected expression, found 'var'` | 3 |
| `expected expression, found '->'` | 2 |
| `expected ')', found 'def'` | 2 |
| `expected expression, found 'package'` | 2 |
| `expected ']', found end of file` | 2 |
| `expected identifier, found 'def'` | 2 |
| `expected identifier, found 'volatile'` | 2 |
| other single cases | 14 |

These are parser work, not rule work. They cover destructuring declarations,
closure arrows, default parameters, map-entry colons, `var`/modifier
declarations, static imports and unterminated-string fixtures.

### AST representation gaps

- GString interpolation expressions are not in the AST, blocking
  `UnnecessaryToString`, `UnnecessaryPackageReference/002` and
  `IllegalPackageReference/002`.
- Annotation arguments remain raw text, blocking `TrailingComma/009`.
- Named method arguments are not represented as `Map`, blocking
  `TrailingComma/019`.
- Anonymous class bodies are not class-start/end nodes, blocking
  `ClassStartsWithBlankLine`, `ClassEndsWithBlankLine` and some block blank-line
  cases.
- There is no parent/container index, which blocks reliable handling of
  collection-held closures, some `TrailingComma` cases and `Indentation`.

### Semantic / type-index gaps

- `ImplementationAsType` and `MissingOverrideAnnotation` need interface and
  superclass resolution.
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

## Attempts that failed and were reverted

- `UnnecessaryNullCheck` argument-reuse suppression did not change the fixture
  and was reverted.
- `UnnecessaryFinalOnPrivateMethod` line-prefix recovery was reverted: the
  parser turns `private final method()` into a call/closure, so no method node
  exists.
- `UnnecessaryDefInMethodDeclaration/013` cannot see `strictfp`: the parser
  produces a variable declaration plus a call.
- `Indentation` was analyzed but not rewritten; it needs its own state machine
  and suppression-aware scope handling.

## Recommended next work

1. Upgrade the parser for destructuring, closure arrows/default parameters,
   map-entry colons, `var`/modifier declarations and static imports. This is the
   single largest ROI (55 cases).
2. Build a lightweight parent/container index, then finish `TrailingComma`,
   `Indentation` and anonymous-class blank-line rules.
3. Add a file-level semantic type/inheritance index for
   `ImplementationAsType` and `MissingOverrideAnnotation`.
4. Finish the remaining configuration rules one batch at a time, always
   refreshing the ledger and recording reverted attempts.
5. Treat metrics and out-of-scope rules separately; do not weaken existing rule
   behavior just to match a fixture.

## Verification

Accepted batches were checked with:

```bash
cargo test -p groovylint-rules
cargo clippy -p groovylint-rules --all-targets --all-features -- -D warnings
python3 benchmarks/refresh_known_differences.py
```

Full-workspace verification remains separate because unrelated architecture
fixture work can fail independently of these rule changes.
