# groovylint

Static analysis for Apache Groovy, with CodeNarc-compatible rules and a path
toward deeper semantic checks such as nullness, type inference, and control-flow
analysis.

> [!IMPORTANT]
> **Status: CodeNarc coverage expansion and semantic-analysis design.** The
> project has a layered rule engine, CodeNarc XML/property loading, parallel file
> processing, a Gradle plugin, and **384 unique CodeNarc 4.0.0 rule classes**
> registered. That is every in-scope rule; Grails (12), Jenkins (7), and Spock
> (3) rules are intentionally unsupported. Architecture dependency rules,
> unannotated nullness analysis, and incremental checking are planned in
> [`ROADMAP.md`](ROADMAP.md); coverage is tracked in
> [`docs/COVERAGE.md`](docs/COVERAGE.md).

## What works today

- Newline-aware Groovy lexer and a recursive-descent parser for common syntax:
  classes, methods, fields, scripts, `if`/`else`, `while`, classic and enhanced
  `for`, `try`/`catch`/`finally`, closures, command-style calls, and common
  expressions.
- A single shared AST traversal with per-node interest masks. Rules implement
  capability interfaces:
  - `TokenRule` consumes the token stream;
  - `AstRule` receives enter/exit events from the shared traversal;
  - `FileRule` is reserved for deferred/file-level analyses.
- CodeNarc XML ruleset loading, including the vendored CodeNarc 4.0.0
  `rulesets/basic.xml` default, plus a native `groovylint.toml` that selects
  rules, architecture and nullness in one file
  ([`docs/CONFIGURATION.md`](docs/CONFIGURATION.md)). XML rulesets are imported
  into the same configuration model.
- Project-wide rules that compare one file with the rest of the project:
  `EnumLiteral` (a string literal where the project declares an enum constant)
  and `I18nText` (raw text passed to an `@I18nText` parameter), backed by a
  declaration index built once per run
  ([`docs/PROJECT-RULES.md`](docs/PROJECT-RULES.md)).
- Parallel file discovery and linting via Rayon, with deterministic output.
- Text and JSON reporters, source snippets, and exit codes.
- All 44 CodeNarc `basic` rules plus `UnnecessarySemicolon`.

### Supported rules

All rules in CodeNarc 4.0.0's `rulesets/basic.xml` are implemented and
registered under their CodeNarc class names:

- empty blocks and declarations: `EmptyIfStatement`, `EmptyElseBlock`,
  `EmptyWhileStatement`, `EmptyForStatement`, `EmptyTryBlock`, `EmptyCatchBlock`,
  `EmptyFinallyBlock`, `EmptySwitchStatement`, `EmptySynchronizedStatement`,
  `EmptyClass`, `EmptyMethod`, `EmptyStaticInitializer`,
  `EmptyInstanceInitializer`;
- conditionals and comparisons: `AssignmentInConditional`,
  `BitwiseOperatorInConditional`, `BrokenNullCheck`, `BrokenOddnessCheck`,
  `ConstantIfExpression`, `ConstantTernaryExpression`,
  `ConstantAssertExpression`, `ComparisonOfTwoConstants`,
  `ComparisonWithSelf`, `DoubleNegative`, `MultipleUnaryOperators`;
- API usage: `BigDecimalInstantiation`, `BooleanGetBoolean`, `ClassForName`,
  `ExplicitGarbageCollection`, `IntegerGetInteger`, `RemoveAllOnSelf`,
  `HardCodedWindowsFileSeparator`, `HardCodedWindowsRootDirectory`,
  `ForLoopShouldBeWhileLoop`;
- declarations and control flow: `AssertWithinFinallyBlock`, `DeadCode`,
  `DuplicateCaseStatement`, `DuplicateMapKey`, `DuplicateSetValue`,
  `EqualsAndHashCode`, `EqualsOverloaded`, `ParameterAssignmentInFilterClosure`,
  `RandomDoubleCoercedToZero`, `ReturnFromFinallyBlock`,
  `ThrowExceptionFromFinallyBlock`.
- token layer: `UnnecessarySemicolon` (from CodeNarc's `unnecessary` ruleset).

Each implemented rule has a minimal Groovy fixture under
`crates/groovylint-cli/tests/fixtures/rules/` and is exercised end-to-end through
the CLI. Beyond that, 3,000 snippets harvested from CodeNarc's own rule tests assert
the line numbers CodeNarc asserts, including 1,400 cases that must stay silent: see
[rule fixtures from CodeNarc](docs/RULE-FIXTURES.md).

## Quick start

Prerequisites: Rustup. The pinned toolchain in `rust-toolchain.toml` is installed
automatically on first use.

```bash
# Show CLI help
cargo run -p groovylint -- --help

# Analyze the bundled fixture
cargo run -p groovylint -- check \
  crates/groovylint-cli/tests/fixtures/basic.groovy

# Machine-readable output
cargo run -p groovylint -- check \
  --format json \
  crates/groovylint-cli/tests/fixtures/basic.groovy

# Focused ruleset (enables the token rule)
cargo run -p groovylint -- check \
  --config crates/groovylint-cli/tests/fixtures/strict.xml \
  crates/groovylint-cli/tests/fixtures/basic.groovy

# Parallelism is explicit; output remains deterministic
cargo run -p groovylint -- check --threads 4 .

# Only the files this branch changed (three-point diff + working tree)
cargo run -p groovylint -- check --changed-baseline origin/develop .

# Only the files a build already computed, one path per line
cargo run -p groovylint -- check --changed-files build/changed-groovy-files.txt .

# Mirror a main-only CI gate: skip every path containing this substring
cargo run -p groovylint -- check --exclude /src/test/ .
```

Restricting the analysis to changed files is what makes the tool usable as a
pre-push gate on a large repository: see
[Changed files only](docs/CHANGED-FILES.md).

Exit codes:

- `0`: no diagnostics;
- `1`: diagnostics found, or a source file failed to parse;
- `2`: usage, configuration, or I/O error.

## Architecture

```text
file discovery
    -> read + lex + parse                     (parallel across files)
    -> one AST traversal
         -> dispatch AstRule events
         -> collect diagnostics
    -> TokenRule phase
    -> FileRule phase (reserved)
    -> normalize + sort + report
```

Rules do not implement their own AST walks. Each `AstRule` declares a
`NodeMask`, and the engine only invokes interested rules for each node. Rule
instances are created per file, so traversal state is not shared across threads.

The CodeNarc compatibility surface currently includes rule names and CodeNarc
class-name lookup. It does not yet implement CodeNarc base properties, rule
properties, suppressions, or `<ruleset-ref>`.

## Parser scope and limitations

The parser intentionally targets common Groovy rather than full language
coverage. Known gaps include:

- `do`/`while` and labeled statements;
- enum constants (skipped rather than represented);
- GString interpolation details and slashy/dollar-slashy strings;
- multi-variable declarations and some command-chain forms;
- no parser error recovery yet: the first syntax error becomes a `ParseError`
  diagnostic for that file.

These are expected to shrink as rules demand more syntax. The parser is
self-developed; see [the architecture notes](docs/ARCHITECTURE.md) for the
rationale and the conformance plan.

## Workspace layout

```text
crates/
  groovylint-core/       spans, source files, diagnostics
  groovylint-syntax/     lexer, AST, parser
  groovylint-semantics/  per-file facts and control-flow graphs (shared)
  groovylint-analysis/   nullness analysis, contracts, type foundation
  groovylint-arch/       architecture DSL, project graph, arch rules
  groovylint-config/     CodeNarc XML ruleset loading
  groovylint-rules/      rule contracts, registry, traversal, engine, rules
  groovylint-cli/        binary, discovery, parallel fan-out, reporters
gradle-plugin/          Gradle plugin, embedded native binaries, publishing config
docs/
  ARCHITECTURE.md        design, parser rationale, compatibility and benchmark plan
```

## Quality gates

```bash
cargo fmt --all
cargo fmt-check
cargo lint
cargo test-all
cargo doc-all
```

- Rust `1.100.0` is pinned in `rust-toolchain.toml`.
- Workspace-level Clippy lints (`all` + `pedantic`) treat warnings as errors in
  CI.
- `.editorconfig` and VS Code settings enable format-on-save and Clippy.
- GitHub Actions runs formatting, Clippy, tests, and documentation checks.
- Dependabot keeps Cargo and GitHub Actions dependencies current.

## Next steps

1. Add multi-case and negative fixtures for every rule, plus engine-wide
   CodeNarc suppression/properties support.
2. Add `UnusedVariable` to exercise scope/symbol facts and deferred file rules.
3. Expand parser coverage from 80%/90% on the public corpora toward full common
   Groovy syntax; re-run the CodeNarc differential and benchmark after each
   parser batch.
4. Implement CodeNarc base-rule properties and comment-based suppression.
5. Then introduce CFG/data-flow and nullness analysis.

## Documentation

- [Next steps / handoff queue](docs/NEXT-STEPS.md)
- [Architecture and open questions](docs/ARCHITECTURE.md)
- [CodeNarc compatibility notes](docs/COMPATIBILITY.md)
- [Roadmap](ROADMAP.md)
- [Syntax front-end design](docs/SYNTAX.md)
- [Autofix design](docs/AUTOFIX.md)
- [Nullness analysis design](docs/NULLCHECK.md)
- [Incremental analysis and caching](docs/PERFORMANCE.md)
- [CodeNarc rule coverage](docs/COVERAGE.md)
- [Baseline and debt ratchet](docs/BASELINE.md)
- [Unified analysis run](docs/UNIFIED-ANALYSIS.md)
- [Architecture rule model](docs/ARCH-RULE-MODEL.md) and [its rule families](docs/ARCHITECTURE-RULES.md)
- [Rule fixtures from CodeNarc](docs/RULE-FIXTURES.md)
- [Gradle plugin](gradle-plugin/README.md)
- [Distribution: Gradle and Maven](docs/DISTRIBUTION.md)
- [Changed files only](docs/CHANGED-FILES.md)
- [Benchmark methodology](benchmarks/README.md) and [local results](benchmarks/RESULTS.md)
- [Contributing](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)

## License

MIT. The vendored CodeNarc basic ruleset is Apache-2.0; see
`crates/groovylint-config/rulesets/basic.xml` for attribution.
