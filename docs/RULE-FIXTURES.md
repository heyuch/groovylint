# Rule fixtures taken from CodeNarc

Current final review:
[CODENARC-FINAL-REVIEW.md](CODENARC-FINAL-REVIEW.md).

Coverage of the real codebase proves a rule is *useful*; it does not prove the rule
is *correct*. CodeNarc ships a fixture for every rule it tests, and those fixtures are
what this corpus is made of.

## Where the corpus comes from

CodeNarc keeps its fixtures inline in `src/test/groovy/**/*RuleTest.groovy`, as string
constants handed to `assertSingleViolation` and friends:

```groovy
final SOURCE = '''
    class MyClass {
        def myClosure = {
            if (x==23) {
            }
        }
    }
'''
assertSingleViolation(SOURCE, 4, 'if (x==23) {')
```

The constant is passed to the rule verbatim, so the line number CodeNarc asserts is a
real line number in the snippet. `benchmarks/harvest_codenarc_fixtures.py` extracts
them:

```bash
git clone --depth 1 --branch v3.7.0 https://github.com/CodeNarc/CodeNarc /tmp/CodeNarc-3.7.0
python3 benchmarks/harvest_codenarc_fixtures.py --codenarc-src /tmp/CodeNarc-3.7.0
```

It writes `fixtures/codenarc/`:

| Path | Contents |
|---|---|
| `<Rule>/<NNN>.groovy` | one snippet |
| `<Rule>/<NNN>.properties` | the `rule.x = ...` the test applied before asserting |
| `expectations.tsv` | `rule`, `case`, `source path`, `expected lines`, `properties` |
| `known-differences.tsv` | cases that do not match yet, with a cause |
| `NOTICE` | Apache-2.0 attribution |

What the harvester has to undo, because the tests are Groovy rather than plain text:

- escapes are processed in every literal, triple-quoted included (`'''` is a plain
  string, not a raw one), and a backslash-newline pair disappears;
- `.stripIndent()` / `.stripMargin()` / `.trim()` after a literal run before the rule
  sees the string;
- some rule families keep their snippets in an abstract test case and fill in
  `getClassName()` / `getTag()`; the subclass supplies the value;
- `assertNoViolations` proves the rule stays quiet, `assertSingleViolation` without a
  line number only requires one violation, and `0` means "the line before the file".

## What it says today

```
2959 cases (1565 expected violations, 1394 expected silence) over 398 rules
2665 match CodeNarc      151 recorded as known differences      143 for rules out of scope
```

Of the 382 rules this project registers, 378 have fixtures. The 20 corpus rules without
a match here are the Grails/Jenkins/CPS rules that `docs/COVERAGE.md` already declares
out of scope.

Architecture note: the analyzer now shares per-file facts/CFG through
`groovylint-semantics`. `Rule::facts()` lets rules request an opt-in plan;
`MissingOverrideAnnotation`, the JDBC reference rules, `Indentation`, the
logger rules and `NoJavaUtilDate` are the first consumers. See
[CODENARC-FINAL-REVIEW.md](CODENARC-FINAL-REVIEW.md#architecture-impact-2026-12-05).

Known differences, by cause:

| Cause | Cases | What it means |
|---|---|---|
| `missed` | 63 | the rule does not report a case CodeNarc reports |
| `false-positive` | 47 | the rule reports a case CodeNarc allows |
| `other-line` | 29 | the rule fires, but points at a different line |
| `ours-parser` | 12 | the snippet uses syntax our parser rejects |

### December 2026 triage

The triage reduced the ledger from 609 to 151 cases. Two fixes were in the
harvester rather than in rules:

- `assertViolations` argument lists were truncated at 600 characters, so a case
  with many expected lines only carried the first four. The corpus expected lines
  are now complete.
- `sourceCodeName` / `sourceCodePath` set in a `@BeforeEach setup()` were lost, so
  path-sensitive rules saw the generated fixture filename instead of the name the
  test intended.

Rules fixed in the same pass:

- `MissingBlankLineBeforeAnnotatedField`: annotation lines, comments and fields
  directly below the class declaration.
- `SynchronizedOnString` and `SynchronizedOnBoxedPrimitive`: resolve field types
  instead of only looking at literals; anonymous-class field scopes included.
- `ThreadGroup`: constructor calls and zero-argument `getThreadGroup()`.
- `ReturnsNullInsteadOfEmptyArray`: closures, nested control flow, ternary
  branches and array casts.
- `RandomDoubleCoercedToZero`: fields, returns and parenthesized casts.
- `UnnecessaryTernaryExpression`: CodeNarc's constant/boolean-condition rules.
- `UnusedVariable`: assignment targets, `@BaseScript`/`@Field`, and
  `ignoreVariableNames` wildcards (remaining whole-rule gap is method scope).
- `BlankLineBeforePackage`: the check is "no blank line before package", with
  blank lines inside block comments ignored.
- `JUnitSetUpCallsSuper` / `JUnitTearDownCallsSuper`: skip the JUnit 4/5
  `@Before*` / `@After*` variants, including the shared unnecessary-method rules.
- `UnnecessaryCallForLastElement`: `get`/`getAt` and `length` forms.
- `SynchronizedOnReentrantLock`: field type inference from initializers, casts,
  nested classes and anonymous classes.
- `BooleanMethodReturnsNull`: infer implicit Boolean returns and analyze closures.
- `DuplicateStringLiteral`: per-class scope, static field and annotation handling,
  and exact `ignoreStrings` values (including whitespace and empty strings).
- `GroovyLangImmutable`: distinguish the Groovy/transform/Javax annotations,
  handle import aliases, and report the annotation line.
- `FieldName` / `VariableName`: wildcard ignores, private static final
  precedence, property-vs-field handling and `@Field` declarations.
- `NestedBlockDepth`: closures, synchronized blocks, catch/finally, switch
  cases, else blocks and builder-call exclusions.
- `UnnecessaryElseStatement`: all branches of an if/else-if chain must return.
- `StatelessClass`: `applyToClassNames` / file selectors, immutable classes,
  final/annotated fields, and name/type ignore patterns.
- `PrivateFieldCouldBeFinal`: constructor detection and `this.field` writes.
- `ConstantIfExpression` / `ConstantTernaryExpression`: list/map literals and
  interpolated strings.
- `MissingNewInThrowStatement`: class literals and `Failure` / `Fault` suffixes.
- `AddEmptyString`, `VolatileArrayField`, `UnnecessaryBigDecimalInstantiation`:
  literal/type edge cases.
- `ObjectOverrideMisspelledMethodName`, `StatelessSingleton`: method signature
  and singleton-pattern matching.
- `NestedSynchronization`: closure and anonymous-class synchronization scopes.
- `UnnecessarySetter` / `UnnecessaryGetter`: implicit receivers, Spock mocks,
  class fields and configuration properties.
- JUnit assertion/field/method rules: truthiness of literals, assertion
  argument positions, `@Rule`/`@ClassRule`, constructors and ignored annotations.
- `SerialVersionUID`, `ToStringReturnsNull`, `UnnecessaryBooleanExpression`:
  field type, implicit/null return and collection-literal edge cases.
- `ReturnNullFromCatchBlock`, `SwallowThreadDeath`, `UnnecessaryConstructor`,
  `UnnecessaryGString`: empty returns, rethrow targets, `super()`-only
  constructors and escaped/interpolated strings.
- `Instanceof`, `ConfusingTernary`, `ConstantAssertExpression`,
  `ConsecutiveStringConcatenation`: wildcard type ignores, parenthesized
  negations, collection asserts and multi-line string literals.
- Remaining JUnit rules: lost tests, assertion requirements, test method
  visibility/return type and expected/timeout annotations.
- `UnusedArray` / `UnusedObject`: top-level statement sequencing and closure
  bodies.

The remaining `ours-parser` cases are still a parser work list, not a rule work
list. The largest remaining groups are indentation spacing rules, type-resolution
rules, and line-attribution differences.

The `ours-parser` cases are a parser work list, not a rule work list. The first pass
over them removed the largest clusters: `def` in a parameter list, modifiers after a
type (`def static X`), method names that are strings (`def 'a test'()`), destructuring
declarations (`def (a, b) = ...`), `{ -> ... }` as a statement, labels
(`given: 'x'`) and SPOCK-style specs. What is left is rarer syntax. The count is pinned by
`PARSER_BUDGET` in the test, so a parser regression fails the build instead of quietly
joining the ledger.

`MethodSize`, `ClassSize`, `AbcMetric` and `CyclomaticComplexity` now use `GMetrics`'
definitions: assignment/branch/condition vectors for ABC (magnitude rounded to one
decimal), decision points for cyclomatic, closure fields and the script body measured as
methods, class thresholds of 0 disabled the way Groovy truth disables them, and
`ignoreMethodNames` read as wildcards.

The rules with the most failing cases, and why they are worth starting with:

| Rule | Failing | Cause |
|---|---|---|
| `Indentation` | 8 | remaining state-machine/suppression edge cases |
| `ImplementationAsType` | 7 | six fixtures only contain the `$badType` placeholder; one parser case |
| `ClosureAsLastMethodParameter` | 4 | closure/call-shape analysis |
| `IfStatementCouldBeTernary` | 4 | block/line attribution and safe-rewrite checks |
| `InconsistentPropertySynchronization` | 4 | field/accessor synchronization analysis |
| `SpaceAroundOperator` | 4 | two internally inconsistent fixtures plus parser cases |
| `CrapMetric` | 3 | metrics engine plus test-coverage data |
| `ExplicitCallToPutAtMethod` | 3 | call shape and line attribution |
| `UnnecessaryNullCheck` | 3 | one dataflow false positive and two comment-only fixtures |
| `ClassSize` / `MethodSize` | 4 | malformed unterminated-string fixtures |
| `NoScriptBindings` | 2 | binding/scope model |
| `JdbcConnectionReference` / `JdbcResultSetReference` | 4 | remaining import/parser fixtures |

Metric rules (`AbcMetric`, `CyclomaticComplexity`, `CrapMetric`) differ in how they
count, which is a different discussion from correctness.

## Running it

`cargo test -p groovylint-rules --test codenarc_fixtures` — about 0.3 s, in-process, no
subprocess per case. It prints:

```
codenarc fixtures: 2665 match, 151 known differences (12 blocked by our parser), 143 for rules out of scope
```

## Fixing a difference

Fix the rule, then delete its row from `known-differences.tsv`. The test fails when a
listed case starts matching, and when a listed case is no longer in the corpus, so the
ledger cannot hide progress or rot. Rows may name a single case
(`EmptyIfStatement/000.groovy`) or a whole rule (`AbcMetric/*`) when every failing case
of that rule shares one cause.

Regenerate the corpus after changing the harvester, not after fixing a rule. To rebuild
the ledger from the current code in one step — it fails if the result is not green —

```bash
python3 benchmarks/refresh_known_differences.py
```

A case where our answer is the correct one and CodeNarc's is not is recorded with the
`better:` reason instead of being fixed. `refresh_known_differences.py` keeps those rows
across a refresh, so a deliberate difference cannot be lost by accident.

## What this does not cover

- Properties outside a test method: a fixture only carries what the test set in the
  method that asserts.
- Rules whose fixtures are generated from other sources (the class-reference rules are
  expanded through their abstract test case, but a new abstract base would need adding
  to the harvester).
- Message wording. Only `(file, rule, line)` is compared, the same key the corpus
  comparison in `docs/COVERAGE.md` uses.
