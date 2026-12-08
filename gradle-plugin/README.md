# groovylint Gradle plugin

Gradle integration for the `groovylint` native analyzer. The plugin is the entry
point for Groovy projects: it embeds the analyzer binaries, extracts the correct
one at runtime, creates lint tasks, and hooks them into `check`.

## Usage

```kotlin
// build.gradle.kts
plugins {
    groovy
    id("io.github.heyuch.groovylint") version "0.2.0"
}

groovylint {
    // Optional. "check" (default) runs lint rules only; "analyze" also runs
    // [architecture], [nullcheck] and project rules from the same configuration.
    command.set("analyze")

    // Optional. Defaults to groovylint's vendored CodeNarc basic ruleset.
    configFile.set(layout.projectDirectory.file("config/codenarc/codenarc.xml"))

    // Optional. Defaults to the number of available processors.
    threads.set(4)

    // Optional. Defaults to false: findings fail the task.
    ignoreFailures.set(false)

    // Nullcheck is opt-in. conservative reports definite null only.
    nullcheckMode.set("conservative") // inferred or strict
    nullcheckContracts.set(layout.projectDirectory.file("config/nullness-contracts.toml"))

    // Optional XML resources (Liquibase changelogs) to report on; the analyzer
    // still reads every changelog under the project for cross-file checks.
    resources.from(fileTree("config/db-scripts") { include "**/*.xml" })

    // Optional debt baseline: accepted findings no longer fail the task.
    baseline.set(layout.projectDirectory.file("config/groovylint-baseline.jsonl"))
}
```

### Checking only the files a branch changed

On a large project, linting every file on every build reports debt the author did
not create. Hand the plugin the changed set once — the same set other static tools
use — and the analyzer checks only those files:

```groovy
// build.gradle (any script that already computes the set, e.g. a shared
// changed-files.gradle script that returns Set<File>)
apply from: "$rootDir/buildScript/changed-groovy-files.gradle"

groovylint {
    changedOnly = true
    changedFiles.from(changedGroovyFiles('main'))   // 'main' | 'test' | 'all'
}
```

- With `changedOnly = true` and an empty set, the task is skipped and the build
  stays green (`groovylint: no changed files, nothing to check`).
- The plugin writes the set to a file inside the task's temporary directory and
  passes `--changed-files`, so the analyzer owns the matching rules and the log
  stays consistent with CLI usage.
- When the build has no `git` (container or restricted image), let whatever does
  have it write the list and hand it over as a file:

  ```groovy
  groovylint {
      changedFilesList.set(layout.projectDirectory.file("build/changed-groovy-files.txt"))
  }
  ```

- Without a build-side set, the analyzer can compute it itself:
  `--changed-baseline origin/develop`, `--changed-since <ref>` or
  `--changed-commits <a,b>`. See
  [Changed files only](../docs/CHANGED-FILES.md).

### One run for the whole build

`groovylint` on the root project runs the analyzer **once** over the whole build
instead of fanning out to every module. The analyzer is project-level: one
process, one discovery pass, one project index. Per-module tasks stay available
for targeted runs.

```bash
./gradlew groovylint                      # one run, all changed files
./gradlew :customer:customer-application:groovylintMain   # targeted
```

The aggregate takes its file set from the build script:

```groovy
groovylint {
    // one of the three; three-point diff, two-point diff or explicit commits
    changedBaseline.set("origin/develop")
    // changedSince.set("HEAD^1")
    // changedCommits.set("abc123,def456")
}
```

Tasks:

- `groovylint` — one analyzer invocation for the whole build (root project).
- `groovylintMain` — lint the `main` source set.
- `groovylintTest` — lint the `test` source set.
- `groovylintNullcheckMain` — run annotation-free/annotated nullness analysis on
  the `main` source set (`nullcheckMode`, optional `nullcheckContracts`).
- `groovylintNullcheckTest` — run nullness analysis on the `test` source set.
- `groovylintNullcheck` — aggregate nullness task for all source sets.
- `groovylint` — aggregate CodeNarc task for all source sets.
- CodeNarc source-set tasks are attached to `check`; nullness tasks are opt-in
  until its false-positive rate is measured.

Run:

```bash
./gradlew groovylint
./gradlew check
```

The plugin version and the embedded analyzer version are the same. To run the
CLI directly from the plugin jar, extract
`META-INF/groovylint/<platform>/groovylint`.

## Supported platforms

- macOS Apple Silicon (`osx-aarch64`)
- Linux x86_64 (`linux-x86_64`), statically linked — no glibc version requirement

The plugin fails with a clear error on unsupported platforms. Windows and Intel
macOS are not part of the first release.

## Native distribution

The plugin jar is an ordinary Maven artifact containing both native binaries:

```text
META-INF/groovylint/osx-aarch64/groovylint
META-INF/groovylint/linux-x86_64/groovylint
```

At execution, the plugin copies the matching binary to the task's temporary
directory, marks it executable, and runs it. There is no runtime download and no
separate native classifier to resolve, so Maven dependency locking, offline
builds, and corporate mirrors work normally.

## Development

```bash
cd gradle-plugin
./gradlew test validatePlugins
```

For a full local integration test, stage a binary:

```bash
mkdir -p gradle-plugin/build/native/osx-aarch64
cp target/release/groovylint gradle-plugin/build/native/osx-aarch64/groovylint
cd gradle-plugin
./gradlew test
```

The plugin tests use a fake executable by default; the embedded-binary test is
skipped unless native resources are present.

## Publishing

Artifacts are published to both Maven Central and the Gradle Plugin Portal from
the release workflow.

Required GitHub Actions secrets:

| Secret | Purpose |
| --- | --- |
| `MAVEN_CENTRAL_USERNAME` | Central Portal user token username |
| `MAVEN_CENTRAL_PASSWORD` | Central Portal user token password |
| `SIGNING_IN_MEMORY_KEY` | ASCII-armored GPG private key |
| `SIGNING_IN_MEMORY_KEY_PASSWORD` | GPG key password, if any |
| `GRADLE_PUBLISH_KEY` | Gradle Plugin Portal API key |
| `GRADLE_PUBLISH_SECRET` | Gradle Plugin Portal API secret |

The Maven Central namespace must be verified for `io.github.heyuch`, and the
Gradle Plugin Portal account must own the `io.github.heyuch.groovylint` plugin ID.

Local publishing validation:

```bash
cd gradle-plugin
./gradlew publishPlugins --validate-only \
  -x signGroovylintPluginMarkerMavenPublication \
  -x signPluginMavenPublication
```

`publishPlugins --validate-only` requires the native binaries to be staged in
`gradle-plugin/build/native/`.

## Versioning

The release tag must match both versions:

- `gradle-plugin/gradle.properties` → `version`
- workspace `Cargo.toml` → `[workspace.package] version`

The release workflow checks this before publishing.
