# Architecture fixture

A dependency-free Gradle multi-module Groovy project used to exercise
`groovylint arch` against a real directory/module tree.

```bash
cargo run -p groovylint -- arch --config architecture.toml .
```

Expected: `policy/policy-api` may use its own application/shared modules and
`claim`'s shared models, but its field of type `com.acme.claim.domain.Claim` is a
cross-business domain dependency and must be reported. `claim/claim-api` is valid.
