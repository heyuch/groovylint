# Architecture fixture

A dependency-free Gradle multi-module Groovy project used to exercise
`groovylint arch` against a real directory/module tree.

```bash
cargo run -p groovylint -- arch --config architecture.toml .
```

Expected findings (10):

- structure: `policy-api -> claim-domain` and `policy-domain -> claim-domain`;
- structure: `policy-infra -> policy-application` (also creates a module cycle);
- `api-security` and `api-scope` on `claim-api`;
- `service-impl-placement` for `ClaimServiceImpl` outside `service.impl`;
- `repository-query-return` for `findAll(): List`;
- `application-no-bean-lookup` for `PolicyApplication.context`;
- `client-no-spring` for `PolicyClient.context`;
- `module-acyclic` for the policy application/infra cycle.

The `refund` root is auto-discovered and needs no configuration change. The
`platform` group supplies `platform-shared-models` through `group:platform.shared`.
`module-composition` is deliberately valid for every modelled root.
