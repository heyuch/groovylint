# Remaining CodeNarc differences: mechanism plan

This document is the durable work log for the remaining CodeNarc fixture
differences.  It is deliberately organized by missing *mechanism*, not by rule,
because most of the remaining rules share the same underlying gap.

Final review and prioritized next steps:
[CODENARC-FINAL-REVIEW.md](CODENARC-FINAL-REVIEW.md).

## Current baseline

```text
2959 corpus cases
2672 matching CodeNarc
 144 known differences
  11 blocked by our parser
 143 cases for rules we do not implement
```

The fixture ledger remains in `fixtures/codenarc/known-differences.tsv`.  A
batch is only committed when `cargo test -p groovylint-rules --test
codenarc_fixtures` is green after `refresh_known_differences.py`; a failed
attempt is reverted and recorded below instead of being hidden in the ledger.

## Mechanism phases

| Phase | Mechanism | Representative rules | Approx. cases | Status |
|---|---|---|---:|---|
| 1 | Trivia / token stream | `Space*`, `Indentation`, `TrailingComma`, blank-line rules | 80 | partial |
| 2 | Semantic index / types | `ImplementationAsType`, `MissingOverrideAnnotation`, `CloseWithoutCloseable`, JDBC/Date/logger rules | 50 | partial |
| 3 | Scope / binding graph | unused variables, parameters, imports, private members | 18 | complete |
| 4 | Control flow / dataflow | unnecessary if/null checks, duplicate constants, instance checks | 25 | partial |
| 5 | Parser / AST completeness | destructuring, `var`, modifier order, empty statements, labels, map colons | 12 | partial |
| 6 | Rule configuration model | `IllegalClassMember`, `FieldName`, `NoDef`, package/path rules | 20 | partial |
| 7 | Javadoc / comment model | empty and missing Javadoc tag rules | 10 | partial |
| 8 | Metrics / external data | `CrapMetric`, size/count edge cases | 5 | partial |

The counts overlap: a rule can need both parser and semantic information.

## Analyzer refactor note (2026-12-05)

Per-file facts and CFG now live in `groovylint-semantics`; `groovylint-rules`
depends on that crate instead of `groovylint-arch`. This did not change CodeNarc
fixture results, and full workspace tests/clippy pass.

P1 rule integration is in place: `Rule::facts()` declares an opt-in `FactPlan`,
the engine unions active rule plans with any external plan, collects `FileFacts`
during the shared traversal, and exposes them as `FileContext.facts` to file
rules. `MissingOverrideAnnotation` uses `CLASSES | METHODS`; the JDBC reference
rules use `CLASSES | IMPORTS | TYPE_REFS` and consume `ImportFact` /
`ReferenceFact`. Facts now include class literals, `instanceof`, qualified
names, catch/closure types and script-level references, and imports carry
suppression metadata. `FactPlan::CONTAINERS`/`FileFacts.collections` now feeds
the shared `ContainerIndex`, which `Indentation` consumes. Logger rules now
consume `FieldFact.initializer` instead of walking field initializer ASTs.
`LocalFact` / initializer-type facts drive `NoJavaUtilDate`, logger rules
consume `FieldFact.initializer`, and `ImplementationAsType` consumes
declaration-type references from `FileFacts`. `CACHE_VERSION` is 7. The
harvester now repairs the unexpanded `$badType` loop placeholder with
`ArrayList`, matching CodeNarc's real test data. P1 is complete.

## Phase 1: trivia / token stream

### Gap

AST nodes have source spans, but whitespace, newlines, comments and punctuation
adjacency are discarded.  Formatting rules currently re-scan raw source and
guess at braces, blank lines, and commas.

### Proposed mechanism

- Add a token view over `ParseOutput.tokens` with:
  - token kind and exact range;
  - leading/trailing trivia ranges (spaces, tabs, newlines, comments);
  - matching delimiters for braces, parentheses and brackets;
  - line-start and indentation metadata.
- Expose a small query API to rules:
  - `token_before/after(span)`;
  - `leading_trivia(span)`, `trailing_trivia(span)`;
  - `is_first_on_line(span)`, `line_start(span)`;
  - `matching_brace(span)` / `opening_brace_of(block)`.
- Migrate formatting rules to this API in small batches.

### Acceptance

- `Space*` and blank-line rules use token/trivia queries rather than ad-hoc
  character scans.
- `TrailingComma` sees the real token before the closing bracket.
- `Indentation` gets a dedicated state machine on top of the token stream.

## Phase 2: semantic index / types

### Gap

Many rules use simple names and local comments as a substitute for type
information.

### Proposed mechanism

- Per-file symbol table:
  - imports: normal, alias, star, static;
  - package and default imports;
  - classes, interfaces, traits, enums;
  - fields, methods, parameters, return types;
  - annotations with qualified name and span.
- Lightweight class hierarchy:
  - local `extends` / `implements`;
  - built-in JDK types and external names from imports;
  - optional project-level index for cross-file inheritance.
- Expression type inference:
  - literals, `new`, casts, fields, variables, method returns;
  - arrays and generics as far as the AST preserves them.

### Acceptance

- `CloseWithoutCloseable`, `MissingOverrideAnnotation`, `ImplementationAsType`,
  JDBC/Date/logger rules no longer rely on local string heuristics.

## Phase 3: scope / binding graph

### Gap

Unused rules currently collect names file-wide; assignment targets, parameters,
imports and shadowing are not modeled consistently.

### Proposed mechanism

- Scope stack: script, class, method, block, closure.
- Declarations and references with binding IDs.
- Read/write distinction and import usage.
- Closure parameters and implicit `it`.

### Acceptance

- Unused variable/parameter/import/private-member rules all use the same
  reference graph.

## Phase 4: control flow / dataflow

### Gap

Several rules need to know whether a branch always returns, whether an
expression is constant, or whether a value can be null.

### Proposed mechanism

- Lightweight CFG over statements.
- Return/throw reachability.
- Constant and Groovy-truth evaluation for literals and collections.
- Null-state facts for simple locals and fields.
- Assignment liveness for discarded objects/arrays.

## Phase 5: parser / AST completeness

### Gap

12 cases are rejected before any rule runs.

### Work list

- remaining switch/closure edge syntax;
- one typed destructuring case;
- malformed fixtures with unterminated strings or truncated files.

The parser budget is pinned at 11. Parser work must be its own commit and must
not increase the budget.

## Phase 6: rule configuration model

### Gap

`RuleProperties` is a string map.  It cannot distinguish absent from explicitly
null, and generic `applyTo*`/wildcard/annotation filters are implemented
inconsistently.

### Proposed mechanism

- Typed property accessors (bool, int, regex, list, nullable).
- Explicit-null sentinel for rules whose CodeNarc defaults are disabled by null.
- Shared wildcard/applyTo/annotation filter helpers.

## Phase 7: Javadoc / comments

### Gap

Doc comments are not attached to declarations.

### Proposed mechanism

- Preserve doc-comment trivia.
- Attach `/** ... */` to class/method/field.
- Parse tags with values, descriptions and line spans.

## Phase 8: metrics / external data

- `CrapMetric` needs coverage input; keep it out of pure static analysis until a
  coverage source is defined.
- Size/count rules need parser and line-count fixes only.

## Attempt log

Newest entries first.

### 2026-12-04 — baseline

- Recorded the `2445 / 371` snapshot.

### 2026-12-04 — first Phase 1 / Phase 2 attempts

Phase 1, formatting/blank lines:

- Fixed `BlockStartsWithBlankLine/001` (inline statement after `{`) and
  `ClassStartsWithBlankLine/041` (empty class).
- `BlockStartsWithBlankLine/005/006/009` needed closure-arrow exceptions; these
  now pass.
- Did **not** add a general token/trivia API yet.
- `MissingBlankLineAfterImports` remains blocked by fixtures containing an
  unexpanded `$lastImport` placeholder.
- `ClassStartsWithBlankLine/027/028` need anonymous class bodies to participate
  in class-start checks.

Phase 2, semantic/type:

- Fixed `CloseWithoutCloseable` for script-level/private/arg close methods,
  `void` return type, and built-in `InputStream` / `Channel` hierarchies.
- The remaining type rules still need a real import/class/expression type
  index; no project-wide resolver was added.
- Fixed `AbstractClassWithoutAbstractMethod` for enhanced mode / superclass
  handling.
- Fixed `EmptyMethodInAbstractClass` for private methods and null-only bodies.
- Fixed `UnnecessaryPublicModifier` for annotated declarations and skipped
  generic methods.
- `UnnecessaryToString`: fixed GString and cast-to-String receivers; two cases
  remain because the AST does not expose expressions inside GString
  interpolation yet. This is now a documented parser/AST gap.
- Small-rule batch: fixed `UnnecessaryReturnKeyword`,
  `UnnecessaryInstantiationToGetClass`, `UnnecessaryBooleanInstantiation`,
  the boxed-type instantiation false positives, and
  `UnnecessaryOverridingMethod`.
- Phase 3 first attempt: `UnusedMethodParameter` now honors CodeNarc's default
  `ignoreRegex` / `ignoreClassRegex`, handles valid `main` signatures, and
  considers references inside anonymous classes. All 5 cases pass.
- `UnusedImport` is now reference-aware for GString interpolation and excludes
  fully-qualified type names from counting as simple-name import uses.
- `UnusedVariable` now uses per-method/script scopes:
  - top-level script statements share one scope;
  - each method gets its own used-name set;
  - implicit closure calls count as references, while `this.method()` does not.
  All 3 remaining cases pass.
- `UnusedPrivateMethod` now includes script-level private methods.
- `UnusedPrivateMethodParameter` now honors anonymous-class references.
  Phase 3 is complete.
- Phase 1 partial: `SpaceAfterOpeningBrace` now handles class braces,
  `ignoreEmptyBlock`, empty class bodies and closure map-entry values.
- Phase 1 continued: `SpaceAfterClosingBrace` and `SpaceBeforeClosingBrace`
  now handle class braces, empty blocks, collection-valued closures, config
  flags and start-line reporting. All non-parser cases pass.
- `SpaceAroundOperator` now handles ternary `?`/`:`, Elvis, bitwise and shift
  operators, plus the parameter-default assignment property. Four cases pass;
  two fixtures are internally inconsistent about that property and two are
  parser-blocked.
- `SpaceBeforeOpeningBrace` now handles collection-held closures and the
  `checkClosureMapEntryValue` property; two non-parser cases pass.
- `ConfusingMethodName` now uses per-class, per-anonymous-body and script-level
  scopes; closure duplicate names are reported. All 3 cases pass.
- `TrailingComma` was retried after documenting the earlier failure. The comma
  check now strips the closing bracket before looking for `,`, fixing four
  false positives. Two cases remain because annotation arguments and named
  method arguments are not represented as `List`/`Map` AST nodes.
- Phase 2 first practical type slice: `NoJavaUtilDate` now resolves imports and
  simple `Date`/`new Date` uses, skips method parameters, and detects
  `Date.parse` / `Date.UTC`. Three cases pass; the import-shadowing case still
  needs a fuller type resolver.
- Phase 4 first attempt: `UnnecessaryIfStatement` now walks every block and
  handles return/expression true/false plus constant branches. Three cases
  pass; `008` still misses its else-map branch because of the parser's block
  shape.
- `UnnecessaryObjectReferences` now scans top-level script statements as a
  sequence as well as nested blocks. All 3 cases pass.
- `ComparisonOfTwoConstants` now treats list/map contents recursively, keeps
  variable map keys but rejects parenthesized keys, and includes `<=>`.
  Three cases pass; one remains parser-blocked.
- `UnnecessarySafeNavigationOperator` now treats list/map literals, `this`,
  `super` and constant constructor calls as non-null receivers. Two cases pass;
  the destructuring case is parser-blocked. A `UnnecessaryNullCheck` attempt
  for argument reuse did not change the fixture and was reverted.
- JUnit assert simplification now only reports real `==`/`!=` assertions:
  `assertTrue(a == b)` and `assertFalse(a != b)`, and `assertTrue(x.is(y))`
  only with exactly one argument. Four cases pass.
- JUnit `assert ... : message` checking now honors
  `checkAssertStatements=true`; `JUnitPublicProperty` only treats classes with
  test methods / `@Test` / `TestCase` as test classes. Three more cases pass.
- Rule configuration attempt: `NoDef.excludeRegex` is implemented, including
  quoted Spock method names and destructuring names. Three cases pass.
- Declaration-head scanning for the three `UnnecessaryDef*` rules now uses the
  line fragment after the previous `;`, and recognizes common explicit types.
  Three cases pass; two constructor/strictfp cases and five parser cases
  remain.
- `IllegalClassMember` now models modifier **sets** rather than single words,
  supports fields, properties, methods, `ignoreMethodNames` wildcards and
  `ignoreMethodsWithAnnotationNames`. Modifier-only class fields that the
  parser leaves as expression statements are handled from source. All 9 cases
  pass.
- `GetterMethodCouldBeProperty` now follows CodeNarc's public-method rule,
  supports static getters and static-final field returns, and honors
  `ignoreMethodsWithOverrideAnnotation`. All 4 cases pass.
- `UnnecessaryPackageReference` now matches auto-import packages exactly (not
  subpackages), exempts `java.lang.Object`, records `instanceof` type
  references, and resolves `import x.*` to the full package. Three cases pass;
  the remaining one is inside a GString interpolation and is parser-blocked.
- Phase 7 first attempt: Javadoc tag rules now treat the immediately following
  line as the tag description. Empty/missing tag behavior matches CodeNarc,
  including a blank `*` line not counting as a description. All 11 empty /
  missing tag cases pass.
- `ClassJavadoc` handles case-insensitive source extensions and
  `applyToNonMainClasses`; both cases pass.
- `MissingBlankLineAfterImports` handles the harvested `$lastImport`
  placeholder, reporting on the first content line after it. All 3 cases pass.
- `NoJavaUtilDate` now recognizes an explicit `java.util.Date` initializer
  even when the simple name is shadowed.
- `FileEndsWithoutNewline` tolerates trailing spaces after the final newline.
- `UnnecessaryDefInMethodDeclaration` recognizes `def` on a constructor.
  The remaining constructor-like case is misparsed as a variable/call.
- Logging rules: `LoggerWithWrongModifiers` now honors
  `allowNonStaticLogger` / `allowProtectedLogger`, and
  `LoggerForDifferentClass` ignores lowercase string logger names. Six cases
  pass.
- Clone rules: `CloneWithoutCloneable` reports the clone method, skips
  subclasses of common cloneable JDK types, and `CloneableWithoutClone`
  requires a no-argument `clone()`. Four cases pass.
- Name pattern rules now apply CodeNarc's precedence order: static, then
  final, then static-final, then private static-final. A custom regex without
  an explicit `staticFinalRegex` disables the built-in static-final default.
  All 3 remaining `FieldName` cases pass.
- JDBC reference rules now resolve imports against `java.sql` / `javax.sql`,
  honor local shadowing imports, and match static-star imports. Three cases
  pass; four remain parser-blocked.
- Security rules: `JavaIoPackageAccess` uses constructor arity, checks
  `FileSystem` receivers, and handles `RandomAccessFile`; `PublicFinalizeMethod`
  requires zero parameters and protected visibility; `System.exit` requires one
  argument. Five cases pass.
- `OptionalCollectionReturnType` now reads generic return-type arguments and
  covers the concrete collection/ map types. `IllegalPackageReference` resolves
  star imports to the imported package and static imports to the owning class
  package. Three cases pass; one is GString/parser-blocked.
- `PublicMethodsBeforeNonPublicMethods` now parses `ignoreMethodNames`. One case
  passes; two still report ignored methods, so the property path needs another
  look before claiming this rule complete.
- `UnnecessaryCast` now uses the literal's natural numeric type (`long` suffix,
  decimal, integer) instead of accepting every numeric target. One case passes.
- `PublicMethodsBeforeNonPublicMethods` wildcard matching had its arguments
  reversed; fixing the order makes `ignoreMethodNames` work and completes the
  remaining two cases. A `UnnecessaryFinalOnPrivateMethod` line-prefix attempt
  was reverted because the parser turns `private final method()` into a call.
- `DuplicateNumberLiteral.ignoreNumbers` now also matches the negative form of
  a parsed positive literal. One case passes; `002` remains malformed (its
  expected line is the literal value `123`).
- `UnnecessaryCatchBlock` only reports when **all** catches merely rethrow.
  `ImportFromSamePackage` now reports non-static wildcard imports from the same
  package. Both cases pass.
- `PackageNameMatchesFilePath` now normalizes path separators to dots and strips
  the source extension before comparing. All 3 cases pass.
- Phase 8 started: `ParameterCount` ignores `@Override` methods. One case
  passes; `ClassSize` / `MethodSize` remain parser-blocked.
- `TrailingComma` was attempted: comma detection was adjusted experimentally,
  but the false positives did not move and the change was reverted. It remains
  a documented failure: the rule needs container/parent context that the AST
  does not currently expose.
- Fixed `UnnecessaryNullCheckBeforeInstanceOf` in both operand orders and
  `UnnecessaryParenthesesForMethodCallWithClosure` for receiver-qualified
  calls.

### Parser / semantic / container pass

- Parser now handles annotations before package/import declarations,
  typed destructuring, closure/lambda arrows and defaults, `def`/`var` params,
  try-with-resources split over lines, empty statements, `var` as an
  identifier, modifier-only fields, switch arrow cases, chained calls,
  `as` casts over line breaks and `?=` assignment. Parser-blocked cases dropped
  from 55 to 12; net known differences dropped from 198 to 155.
- Added `ContainerIndex` for list/map spans and made `Indentation` skip
  Javadoc/comment lines, collection continuation lines and closing braces;
  five indentation cases now pass.
- Added a file-level `TypeIndex` for class/interface inheritance and method
  signatures; `MissingOverrideAnnotation` now works through superclasses,
  interfaces, nested classes and anonymous classes. All six override cases pass.
- Anonymous class bodies are now handled by `ClassStartsWithBlankLine` and
  `ClassEndsWithBlankLine`; all four anonymous-class blank-line cases pass.
- `ImplementationAsType` now consumes declaration type references from
  `FileFacts`; the harvester repairs `$badType` to `ArrayList`, matching the
  CodeNarc test source. All 7 cases pass, including closure/destructuring.

Result after this attempt:

```text
2672 matching
 144 known differences
  11 parser-blocked
```
