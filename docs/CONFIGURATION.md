# Configuration

groovylint reads one configuration file per run. The native format is
`groovylint.toml`; a CodeNarc XML ruleset is still accepted and is **imported**
into the same model, so there is no second execution path for legacy rule sets.

```bash
groovylint check   --config groovylint.toml .     # lint rules from [rules]
groovylint arch    --config groovylint.toml .     # architecture from [architecture]
groovylint analyze --config groovylint.toml .     # everything the file enables
groovylint check   --config codenarc.xml .        # legacy import, rules only
```

## Format detection

`--config` (and `--rules`) accept either format; the content decides:

| First non-space character | Treated as |
|---|---|
| `<` | CodeNarc XML ruleset (imported) |
| anything else | TOML |

A TOML file that only carries `targets` / `rule` / `structure` at the top level is
a standalone `architecture.toml`, not a `groovylint.toml`. `arch` and
`analyze --arch-config` keep reading those unchanged.

## Reference

```toml
version = 1

[analysis]
# Lowest severity that fails the run: info | warning | error.
# Omitted means any finding fails.
fail_on = "error"

[rules]
# Merge another rule set: a native TOML file or a CodeNarc XML ruleset.
# Paths are relative to this file; local entries win over included ones.
include = ["../codenarc/codenarc-bug.xml"]

# Shorthand: severity only. "off" disables a rule.
EmptyIfStatement = "warning"
UnnecessarySemicolon = "off"

# Full form: severity, enable flag and rule properties.
EnumLiteral = { severity = "warning" }
I18nText = { severity = "warning", properties = { strict = false } }

# CodeNarc class ids are accepted too; the canonical name is preferred.
"org.codenarc.rule.basic.EmptyIfStatementRule" = "warning"

[project.enums.visibility]
public_modules = ["component-*"]
shared_module_suffixes = ["-shared-models", "-models", "-client"]

[[project.enums.visibility.allow]]
from = "policy:*"
modules = ["claim:claim-shared-models"]

[architecture]
version = 1
[architecture.targets]
api = { type = "module", name = "*-api" }
[[architecture.rule]]
id = "module-acyclic"
target = { type = "module", path = "**" }
# local | edge | global. Inferred from the constraint: acyclic/children/counts
# are global. A global rule is skipped in a changed-files run.
scope = "global"
[architecture.rule.must]
acyclic = true

[nullcheck]
enabled = true
mode = "conservative"   # conservative | inferred | strict
contracts = "nullcheck-contracts.json"
marked_only = false
initialization_check = true

[baseline]
file = ".groovylint/baseline.jsonl"
```

Unknown sections and keys are reported as warnings and ignored; a typo therefore
does not silently disable a check.

### Fail threshold

By default any finding fails the run. `[analysis] fail_on` (or `--fail-on`)
raises the bar, which is how a project enforces one rule without blocking on
advisory ones:

```toml
[analysis]
fail_on = "error"

[rules]
"org.codenarc.rule.convention.CompileStaticRule" = "error"
I18nText = "warning"
```

Warnings are still reported and counted; only findings at or above the threshold
change the exit code. With a baseline, new and stale entries fail regardless of
severity.

### Rules

| Value | Meaning |
|---|---|
| `"off"`, `"none"`, `"disabled"` | Rule disabled. |
| `"info"`, `"warning"`, `"warn"`, `"error"` | Enabled with that severity. |
| `true` / `false` | Enabled/disabled with the rule's default severity. |
| table | `enabled`, `severity`, `properties`. |

A rule id is either the canonical name (`EnumLiteral`) or a CodeNarc class name
(`org.codenarc.rule...`). The registry resolves both; an id it cannot resolve is
reported as `warning: unknown rule ...`.

`properties` values must be scalars and are passed to the rule as strings, the
same representation CodeNarc properties use.

`include` accepts a list of rule sets, each resolved relative to the including
file. An included file may be a native configuration or a CodeNarc XML ruleset
and may include further files (cycles and missing files are errors). Only its
`[rules]` section is merged; its other sections are ignored with a warning. A
rule defined in the including file always wins, by canonical name or by
CodeNarc class.

### Liquibase changelogs

`[liquibase]` checks XML changelogs under `**/db-scripts/**`. It reads every
changelog of the project as context and reports only the files selected with
`--resource`, which is how the "one table lives in one changelog" check works in
a changed-files run:

```toml
[liquibase]
include_rollback = false
severity = "warning"

[[liquibase.forbid]]
element = "sql"
note = "不允许 raw SQL"

[[liquibase.forbid]]
element = "column"
attribute = "defaultValue"
value = "0"
under = "addColumn"
```

```bash
groovylint check --config groovylint.toml \
  --resource customer-infrastructure/src/main/resources/db-scripts/db-ddl/new.xml .
```

`[[liquibase.require]]` is the positive form: elements that match a selector
must carry an attribute with a given value.

```toml
[[liquibase.require]]
element = "column"
attribute = "name"
value = "tenant_code"
under = "createTable"          # only column definitions, not index columns
required_attribute = "type"
required_value = "varchar(20)"
case_insensitive = true        # SQL type spellings vary in case
```

Cross-file checks (table-in-multiple-files, not-included) stay inside one module:
the module is derived from the file path, so two modules may use the same table
name without a finding, matching the reference checker.

### MyBatis mapper XML

`[mybatis]` checks `*Mapper.xml` resources:

```toml
[mybatis]
severity = "warning"
forbid = ["delete"]            # statement elements that must not exist
sql_literals = true            # quoted SQL literals must be #{} parameters
allow_literals = ["%", "%*%"]  # glob allow-list for legitimate constants
```

`--resource` selects which mapper files are reported on; like the changelog
checks, only selected files produce findings. A helper function is a literal
inside `<select>`/`<update>`/`<insert>`/`<delete>`/`<sql>` text, outside `#{}`.

### Architecture field contracts

`fieldType` enforces the declared type of a field. It accepts explicit types or
a declaration kind resolved through the project index, and several entries cover
several fields:

```toml
[architecture.targets.po-class]
type = "class"
name = "*PO"

[[architecture.rule]]
id = "po-status-enum"
target = "po-class"
because = "状态字段必须使用枚举"
[architecture.rule.must]
fieldType = [{ name = "status", kind = "enum" }]
```

`kind = "enum"` accepts any project enum; `type = ["ActiveOrInactiveEnum"]`
pins one. `returnsConstantOf = { from = ["any"] }` requires every `return` to be
a `static final` field.

`notReturnsNull = true` rejects a literal `return null` in every method selected
by the target. It is a naming/API policy check (for example, repository `load*`
methods), independent of the nullness analyzer:

```toml
[architecture.targets.load-method]
type = "method"
name = "load*"

[[architecture.rule]]
id = "load-must-not-return-null"
target = "load-method"
because = "load methods must not return null"
[architecture.rule.must]
notReturnsNull = true
```

The constraint joins the nullness of every return path using the analyzer's
method summaries: local branches, assignments, ternaries, and annotated or
contracted callees are considered. A method whose return can be `Null` or
`MaybeNull` is reported. External calls without a contract are `Unknown` and are
not reported; a literal `return null` is still detected when no summary is
available. Cross-file annotation summaries and per-return spans are tracked in
ROADMAP §7.8.

`notDelegatesTo` reports methods whose whole body forwards to one collaborator.
The method target selects the candidates, and the constraint names the delegate
target(s); the delegate is matched by the receiver's declared type (resolved
through the project index):

```toml
[architecture.targets.service-method]
type = "method"
in = "service-class"

[architecture.targets.repository]
type = "class"
name = "*Repository"

[[architecture.rule]]
id = "no-thin-service-wrappers"
target = "service-method"
because = "call the repository directly"
[architecture.rule.must]
notDelegatesTo = { targets = ["repository"], guards = ["SysParamAssert", "ParamAssert"], prefixes = ["load", "get", "find"], allowVoid = true }
```

Accepted shapes, optionally preceded by the configured guard calls:
`return delegate.call(...)`, `value = delegate.call(...); return value`,
`value = delegate.call(...)` (the declaration and return in either order), and
`delegate.call(...)` as a void statement. The method body must contain nothing
else; `prefixes` restricts the callee name and `allowVoid` enables the statement
form.

Module rules ignore references inside the same module and references outside the
project (libraries have no module to compare), so
`dependOnlyOn = ["client-module"]` describes project module dependencies rather
than every import.

### Project index

A changed-files run needs the project-wide enum and `@I18nText` index. Building it
costs about a second on a 25k-file repository, which is wasted when many module
tasks run it in the same build. Build it once and reuse it:

```bash
groovylint index --project-root . --output build/groovylint/project-index.json .
groovylint check --config groovylint.toml \
  --project-index build/groovylint/project-index.json \
  --changed-files changed.txt .
```

The index holds declarations only; `[project.enums.visibility]` is applied from
the configuration at run time, so changing visibility does not rebuild it. The
Gradle plugin registers a `groovylintIndex` task on the root project and passes
its output to every `groovylint<SourceSet>` task. The index file is JSON; for the
reference monorepo it is ~6 MB.

`groovylint index` is incremental: it writes a `<file>.stamp` sidecar holding the
newest source mtime (nanoseconds) and skips the scan when no source is newer.
A second unchanged run costs the discovery walk (~0.7 s on 25k files) instead of
the full parse; touching any source rebuilds it.

### Analyzers per command

| Command | Runs |
|---|---|
| `check` | `[rules]` only. `[architecture]` / `[nullcheck]` are ignored with a note. |
| `arch` | `[architecture]` only. `[rules]` are ignored with a note. |
| `nullcheck` | Nullness analysis with the command-line options (no config). |
| `analyze` | Every section the file enables. |

### Precedence

1. Explicit command-line flags (`--rules`, `--arch-config`, `--baseline`,
   `--nullcheck`, ...).
2. `--config` sections.
3. Built-in defaults (`check` without a configuration uses the vendored CodeNarc
   basic ruleset; `analyze` enables nothing until a section selects it).

## Migration from CodeNarc XML

The XML importer maps `<rule class="...">` entries and their `<property>`
children onto `[rules]` entries. `<ruleset-ref>` and `<description>` are accepted
as before (`<ruleset-ref>` is reported as unsupported and ignored).

To migrate, translate each `<rule>` into a `[rules]` line; a rule set that only
used CodeNarc classes can be replaced one line at a time:

```xml
<ruleset>
  <rule class="org.codenarc.rule.basic.EmptyIfStatementRule"/>
</ruleset>
```

```toml
[rules]
EmptyIfStatement = "warning"
```

The native format additionally supports per-rule severity overrides, which the
CodeNarc format has no place for.
