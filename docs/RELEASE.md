# Releasing

Everything a human has to do around a release. The pipeline itself is in
[`DISTRIBUTION.md`](DISTRIBUTION.md) §1.1 and `.github/workflows/release.yml`; this
file is the checklist that runs *before* and *after* it.

Two of these steps cannot be automated because they are account setup: a Maven Central
namespace and a Gradle Plugin Portal API key. Both are one-time.

## 1. Accounts and namespaces (one-time)

### Maven Central

1. Sign up at <https://central.sonatype.com> **with the GitHub account** `heyuch`.
   Signing up with GitHub provisions and verifies `io.github.heyuch` automatically,
   because GitHub already proves ownership of that identity. If the namespace is not
   there afterwards, ask Central Support — do not add a DNS TXT record, which is for
   domain namespaces and would not help.
2. Profile → **Generate User Token**. The username and password it shows are the
   credentials for publishing; they are *not* the account login. Use them as
   `MAVEN_CENTRAL_USERNAME` and `MAVEN_CENTRAL_PASSWORD`.

Requirements the build already satisfies: POM metadata (`name`, `description`, `url`,
`licenses`, `developers`, `scm`), sources and javadoc jars, signatures for every
artifact, no `SNAPSHOT`.

### Gradle Plugin Portal

1. Create an account at <https://plugins.gradle.org/user/register>, again logging in
   with GitHub as `heyuch`. Logging in with GitHub is what makes
   `io.github.heyuch.groovylint` attributable to you; the Portal rejects plugin ids
   whose namespace it cannot trace to the publisher.
2. Profile → **API Keys** → generate a key. It shows two values: use them as
   `GRADLE_PUBLISH_KEY` and `GRADLE_PUBLISH_SECRET`.

There is **no separate step to register the plugin id**. The first `publishPlugins`
creates it. That first version goes through a manual review (usually a few days,
accompanied by an email); later versions publish automatically.

Rules the Portal applies, all already satisfied: the id and the Maven group share the
top-level namespace (`io.github.heyuch`), no `SNAPSHOT`, `website` and `vcsUrl` are set
and reachable, a description and tags exist, and the plugin declares Gradle feature
compatibility (it does: configuration cache).

### GPG

The key's public half must be on a keyserver, or Central's verification rejects the
deployment:

```bash
gpg --list-secret-keys --keyid-format=long          # find the key id
gpg --armor --export <KEY_ID> | curl -T - https://keys.openpgp.org
```

Then store `gpg --armor --export-secret-keys <KEY_ID>` as `GPG_PRIVATE_KEY` and its
passphrase as `GPG_PASSPHRASE`. Empty passphrases are rejected by the publishing
plugin, so use one.

## 2. Secrets on the `release` environment

Create the environment `release` in the repository settings and put these on it. The
workflow job declares `environment: release`, which is what actually exposes them —
without that line the job receives empty strings rather than failing.

| Secret | Value |
|---|---|
| `MAVEN_CENTRAL_USERNAME` | Central Portal user-token username |
| `MAVEN_CENTRAL_PASSWORD` | Central Portal user-token password |
| `GPG_PRIVATE_KEY` | ASCII-armored private key |
| `GPG_PASSPHRASE` | that key's passphrase |
| `GRADLE_PUBLISH_KEY` | Plugin Portal API key |
| `GRADLE_PUBLISH_SECRET` | Plugin Portal API secret |

## 3. Prepare the version

Three places must agree; the workflow refuses to publish when they do not:

- `Cargo.toml` → `[workspace.package] version`
- `gradle-plugin/gradle.properties` → `version`
- the release tag → `v<version>`

Move `CHANGELOG.md`'s `[Unreleased]` section to `[<version>] - <date>`.

## 4. Dry runs before the tag

The two things most likely to be wrong are the plugin metadata and the Portal's view of
it. Both can be checked without publishing:

```bash
cargo test --workspace
(cd gradle-plugin && ./gradlew check validatePlugins)
(cd gradle-plugin && GRADLE_PUBLISH_KEY=… GRADLE_PUBLISH_SECRET=… ./gradlew publishPlugins --validate-only)
```

`--validate-only` runs every Portal check (id, metadata, compatibility declaration)
without uploading, so the manual review has nothing to object to.

## 5. Release

1. Draft a GitHub Release with tag `v<version>` on the commit to ship, and publish it.
   Publishing is the trigger: a Maven Central coordinate is permanent, so the deliberate
   act is the release, not a tag push.
2. The workflow builds both platforms, runs the tests, attaches
   `groovylint-<version>-<platform>.tar.gz` and `SHA256SUMS` to the release, then
   publishes to Central and to the Portal.
3. If it fails part-way, fix and re-run with **workflow_dispatch** — the version comes
   from the repository, so a re-run is idempotent for everything that did not already
   land. A coordinate that already reached Central cannot be replaced; publish a new
   version instead.

## 6. Verify after the pipeline is green

A build that resolves only from the public repositories is the acceptance test:

```bash
mkdir /tmp/accept && cd /tmp/accept
cat > settings.gradle.kts <<'EOF'
pluginManagement { repositories { mavenCentral(); gradlePluginPortal() } }
EOF
cat > build.gradle.kts <<'EOF'
plugins { id("io.github.heyuch.groovylint") version "<version>" }
EOF
mkdir -p src/main/groovy && echo 'class A { def x = 1 }' > src/main/groovy/A.groovy
gradle check --refresh-dependencies
```

- Central shows the deployment under **Deployments**; the first one may sit in review.
- The Portal page `https://plugins.gradle.org/plugin/io.github.heyuch.groovylint` exists
  and lists the version once approved.
- `dist/SHA256SUMS` on the release matches the downloaded archives:
  `shasum -a 256 -c SHA256SUMS`.

## 7. When signing fails

```
> Task :signGroovylintPluginMarkerMavenPublication FAILED
org.bouncycastle.openpgp.PGPException: cannot recognise keyAlgorithm: 18
```

Algorithm 18 is EdDSA: the secret is an Ed25519 key and Gradle's in-memory signatory
cannot sign with it. Nothing was uploaded — the failure happens before the deploy — so
the fix is to replace the key and re-run, not to publish a new version.

Generate a signing-only RSA key (Gradle, BouncyCastle and Central all handle it without
special cases):

```bash
gpg --quick-generate-key "heyuch (release signing) <you@example.com>" rsa4096 sign 2y
gpg --list-secret-keys --keyid-format=long          # note the key id
gpg --armor --export-secret-keys <KEY_ID> > release-signing.asc
gpg --armor --export <KEY_ID> | curl -T - https://keys.openpgp.org
```

Then replace both secrets on the `release` environment (multi-line values must come
from a file, not an inline flag) and re-run the workflow:

```bash
gh secret set --env release GPG_PRIVATE_KEY < release-signing.asc
gh secret set --env release GPG_PASSPHRASE
gh workflow run release.yml --ref main
rm release-signing.asc
```

The alternative — keeping the Ed25519 key and switching the build to `useGpgCmd()` —
puts the private key on the runner's disk and needs GnuPG in the image, which is worse
for the same result.

## 8. Adding a platform

Both lists must change together, and the workflow comment says so:

- `.github/workflows/release.yml` → the `native` matrix (`platform`, `runner`, `target`)
- `gradle-plugin/build.gradle.kts` → `verifyNativeBinaries`

`platform` is the key `NativeBinary.detectPlatform()` returns at runtime
(`osx-aarch64`, `linux-x86_64`), so a new platform also needs a branch there and the
supported list in its error message. Each platform adds roughly 4.5 MB to the plugin
jar, which every user downloads — that is the moment to move to the per-platform
artifacts in [`DISTRIBUTION.md`](DISTRIBUTION.md) §3 (option B).
