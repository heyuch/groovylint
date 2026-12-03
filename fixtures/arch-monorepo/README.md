# Architecture fixture

A dependency-free Gradle multi-module Groovy project used to exercise
`groovylint arch` against a real directory/module tree.

```bash
cargo run -p groovylint -- arch --config architecture.toml .
```

Expected findings:

1. `policy/policy-api` may use its own application/shared modules, `claim`'s shared
   models and the platform shared models, but its field of type
   `com.acme.claim.domain.Claim` is a cross-business domain dependency and is reported.
2. `claim/claim-api` is missing `@ApiSecurity` and is reported by the generic class rule.

The `refund` root is auto-discovered and needs no configuration change. The
`platform` group supplies `platform-shared-models` through `group:platform.shared`.
