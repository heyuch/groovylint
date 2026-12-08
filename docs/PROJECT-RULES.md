# Project-wide rules

Two rules need to know what the **rest of the project** declares:

| Rule | Needs |
|---|---|
| `EnumLiteral` | every enum constant in scope (name → declaring enum/module/package) |
| `I18nText` | every method marked `@I18nText` and every `@I18nText` parameter |

CodeNarc rules are per-file; a single AST cannot answer "does this project already
declare `YesOrNoEnum.Y`?" or "is that call a message producer?". groovylint keeps
those rules per-file and hands them a project index instead of growing the fact
layer with rule-specific shapes.

## Pipeline

```
discovery
   │
   ├─ pre-pass (only when a configured rule asks for it)
   │    read every file in scope
   │    skip files whose text cannot contribute
   │      - no `enum`     → cannot declare an enum
   │      - no `I18nText` → cannot declare a contract
   │    parse the rest, collect declaration symbols
   │    build ProjectIndex (enums, i18n, modules) + visibility
   │
   ├─ main pass: read, parse, lint (rules read `FileContext::project`)
   │
   └─ arch / nullness / baseline / report (unchanged)
```

The filter is conservative: a file that mentions `enum` in a comment costs one
extra parse, a file that declares an enum but not the word cannot exist. This
keeps the common case at one full parse; only the small share of files that
declare contracts is parsed twice.

`--changed-files` runs still index **all discovered files**, while findings are
reported only for the changed set: the declaration is usually in an unchanged
file, the violation in a changed one. The index extent is printed so "0 findings"
is distinguishable from "nothing indexed":

```
project index: 42 enum constant(s), 7 i18n producer(s), 3 i18n sink(s) from 12 file(s)
```

The project index is not part of `--cache-dir` yet; the text filter is what keeps
the pre-pass cheap. A Gradle task that analyzes one module must pass
`--project-root <build root>`, otherwise the index only sees that module's source
roots and cross-module enums/producers are missing.

---

## `EnumLiteral`

Reports a string literal that stands in for an enum constant the project already
declares.

```groovy
// claim/claim-shared-models
enum YesOrNoEnum { Y, N }

// claim/claim-domain
if (order.yesOrNo == 'Y') { }   // EnumLiteral
```

### Where it looks

Only the shapes Groovy uses to ask "is this value that code":

| Shape | Example |
|---|---|
| equality | `x == 'Y'`, `'Y' != x` |
| switch | `switch (x) { case 'Y': ... }` |
| `equals` | `x.equals('Y')`, `x.equalsIgnoreCase('Y')` |
| membership | `x in ['Y', 'N']` |

A comparison of two literals (`'A' == 'B'`) is left to
`ComparisonOfTwoConstants`; GStrings, values without an enum, and non-comparison
uses (`log.info('Y')`, `def x = 'Y'`) are not reported.

### Matching

1. the literal must be **code-shaped**: `^[A-Z][A-Z0-9_]*$` (`Y`, `YES`,
   `Y_CODE`; not `yes`, `Yes`, `Y-1`);
2. an enum constant with exactly that name must exist;
3. the declaring enum must be **visible** from the file.

### Visibility

Visible means any of:

- same module;
- same package;
- explicitly imported, or covered by a wildcard import;
- the declaring module matches `project.enums.visibility.public_modules`
  (`*` does not cross `:`, so `component-*` matches `component-utils` but not
  `component-dsl:component-dsl-domain`);
- the last module-id segment ends with one of
  `project.enums.visibility.shared_module_suffixes` (`claim:claim-shared-models`
  matches `-shared-models`);
- an explicit `[[project.enums.visibility.allow]]` entry matches both modules.

```toml
[project.enums.visibility]
public_modules = ["component-*"]
shared_module_suffixes = ["-shared-models", "-models", "-client"]

[[project.enums.visibility.allow]]
from = "policy:*"
modules = ["claim:claim-shared-models"]
```

`shared_module_suffixes` has no default: the shared surface of a business root is
a project convention, so the project states it. With no configuration, only the
structural cases (same module, same package, an import) are visible.

### Output

```
OrderService.groovy:8:24: warning[EnumLiteral] The string literal `Y` used with
`==` against `yesOrNo` matches the enum constant `YesOrNoEnum.Y`; use the enum
constant instead
  help: Replace `Y` with YesOrNoEnum.Y; if the value is not one of that enum's
  codes, rename one side so the difference is visible
```

### Known limitations

- The enum-constant list is matched by **name**; the parser discards enum
  constructor arguments, so `Y('Y')` is not indexed by its value.
- No receiver typing: the rule cannot prove that the compared field is that enum.
  Visibility is the precision mechanism; a same-named constant in an unrelated
  module does not produce a finding.
- Only comparison shapes, by design. A string field that should be an enum
  (`DTO.payload.status`) belongs to a type-level check, not this rule.

---

## `I18nText`

Enforces the annotation contract:

- a method annotated `@I18nText` **produces** internationalized text;
- a parameter annotated `@I18nText` **accepts only** internationalized text.

```groovy
class Panic {
    static void noAuth(@I18nText String msg) { }      // sink

    @I18nText
    static String getMessage(String key) { ... }      // producer
}

Panic.noAuth('Please log in')                          // finding
Panic.noAuth(Panic.getMessage('login.required'))       // ok
```

### Resolution

The index maps producers by **method name** and sinks by
**(method name, written arity)**; parsing alone has no type information, so a call
site can only match what it spells.

- A receiver that names a class (`Panic.noAuth(...)`) narrows candidates to that
  owner; constructors (`new BizException('code', 'msg')`) match their class
  arity.
- When several candidates share name and arity, a parameter position is checked
  only when **every** candidate marks it as a sink. A disagreement is not
  reported: without types it would be a guess.
- Over-matching a producer suppresses a finding rather than inventing one.

### What counts as text

| Kind | Examples |
|---|---|
| `raw` | `'Please log in'`, `"Order $id failed"`, `'a' + 'b'`, `flag ? getMessage() : 'b'` |
| `message` | `Panic.getMessage(...)`, `''`, a local assigned from a message, `message + message` |
| `unknown` | anything else (branches, field reads, other calls) |

Raw arguments are reported. `null` and the empty string are not, and local
variables are tracked linearly in source order, so
`def msg = Panic.getMessage('x'); Panic.noAuth(msg)` is clean while
`def msg = 'x'; Panic.noAuth(msg)` is not.

A sink parameter whose own default value is raw text is reported at the
declaration: `static void fail(@I18nText String msg = "Failed")`.

### `strict`

Off by default. With `strict = true`, any call that is not a known producer is
treated as text of unknown origin and reported:

```groovy
Panic.noAuth(Texts.describe(order))   // unknown origin: annotate Texts.describe
```

Use it while migrating a module to the contract; turning it on for a codebase
whose producers are not annotated yet reports every unannotated producer. There
is no type information, so the mode does not distinguish `String`-returning calls
from others; a call that returns a non-string is a type error anyway.

```toml
[rules]
I18nText = { severity = "warning", properties = { strict = true } }
```

### Known limitations

- No type inference: overloads with the same arity are resolved by the
  consistency rule, not by the receiver's type.
- Property-form producers (`messages.message`, `messages.getMessage()`) are not
  tracked as getter calls.
- A producer's own body is not checked (an `@I18nText` method may still return a
  literal).
- Varargs calls match by written arity.

---

## Enabling

```toml
# groovylint.toml
version = 1

[rules]
EnumLiteral = "warning"
I18nText = { severity = "warning", properties = { strict = false } }
```

Neither rule is part of the default basic ruleset. See
[`CONFIGURATION.md`](CONFIGURATION.md) for the full configuration format and
[`UNIFIED-ANALYSIS.md`](UNIFIED-ANALYSIS.md) for the pipeline this extends.

Fixtures: `fixtures/project-rules/`. Tests:
`crates/groovylint-rules/tests/project_rules.rs` (rule semantics) and
`crates/groovylint-cli/tests/project_rules.rs` (configuration and changed-files
behavior).
