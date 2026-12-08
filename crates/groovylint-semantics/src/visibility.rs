//! Which enum declarations a file may use.
//!
//! A project-wide constant name is not enough to say "use the enum": the same
//! code (`Y`, `N`, `FAILED`) is declared by many enums, most of them internal to
//! one module. Visibility answers "which of these declarations could this file
//! actually import", and it is configuration, not an AST fact:
//!
//! - same module, same package, or an explicit/wildcard import always counts;
//! - `public_modules` marks flat modules every module may import from
//!   (`component-utils` and friends);
//! - `shared_module_suffixes` marks the shared surface of a business root
//!   (`claim:claim-shared-models`, `output:output-client`), matched on the last
//!   module-id segment;
//! - `allows` covers the remaining module-to-module relationships explicitly.
//!
//! Patterns use `*` (any run of characters except `:`) and `?` (one character),
//! the same convention the architecture DSL uses, so a single `*` never swallows
//! a module path separator.

use groovylint_syntax::ast::ImportDecl;

use crate::project::EnumConstant;

/// One explicit "modules of `from` may use `modules`" relationship.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VisibilityAllow {
    /// Module pattern of the use site.
    pub from: String,
    /// Module patterns of the declaration site.
    pub modules: Vec<String>,
}

/// The configured enum visibility policy.
///
/// The default is empty on purpose: without configuration only the structural
/// cases (same module, same package, an import) are visible.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EnumVisibility {
    /// Module patterns whose enums are importable from any module.
    pub public_modules: Vec<String>,
    /// Last-segment suffixes that mark a module as a shared surface.
    pub shared_module_suffixes: Vec<String>,
    /// Explicit exceptions.
    pub allows: Vec<VisibilityAllow>,
}

impl EnumVisibility {
    /// Returns whether `constant` is visible from a file with this module,
    /// package and import list.
    #[must_use]
    pub fn allows(
        &self,
        constant: &EnumConstant,
        file_module: &str,
        file_package: Option<&str>,
        imports: &[ImportDecl],
    ) -> bool {
        if constant.module == file_module {
            return true;
        }
        if constant.package.is_some() && constant.package.as_deref() == file_package {
            return true;
        }
        if is_imported(constant, imports) {
            return true;
        }
        if self
            .public_modules
            .iter()
            .any(|pattern| pattern_matches(pattern, &constant.module))
        {
            return true;
        }
        if self
            .shared_module_suffixes
            .iter()
            .any(|suffix| last_segment(&constant.module).ends_with(suffix))
        {
            return true;
        }
        self.allows.iter().any(|allow| {
            pattern_matches(&allow.from, file_module)
                && allow
                    .modules
                    .iter()
                    .any(|pattern| pattern_matches(pattern, &constant.module))
        })
    }

    /// Returns whether the policy is the structural default.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.public_modules.is_empty()
            && self.shared_module_suffixes.is_empty()
            && self.allows.is_empty()
    }
}

/// Returns whether the enum is imported by name or through a wildcard import.
fn is_imported(constant: &EnumConstant, imports: &[ImportDecl]) -> bool {
    imports.iter().any(|import| {
        if import.is_static {
            return false;
        }
        if import.path == constant.fqn {
            return true;
        }
        let Some(package) = &constant.package else {
            return false;
        };
        import.path.strip_suffix(".*") == Some(package.as_str())
    })
}

/// Returns the last `:`-separated segment of a module id.
fn last_segment(module: &str) -> &str {
    module.rsplit(':').next().unwrap_or(module)
}

/// Matches a `*`/`?` pattern where `*` never crosses a module separator.
#[must_use]
pub fn pattern_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    wildcard(&pattern, &value)
}

fn wildcard(pattern: &[char], value: &[char]) -> bool {
    let Some((head, rest)) = pattern.split_first() else {
        return value.is_empty();
    };
    match head {
        '*' => {
            if wildcard(rest, value) {
                return true;
            }
            let Some((first, tail)) = value.split_first() else {
                return false;
            };
            *first != ':' && wildcard(pattern, tail)
        }
        '?' => value
            .split_first()
            .is_some_and(|(_, tail)| wildcard(rest, tail)),
        expected => value
            .split_first()
            .is_some_and(|(first, tail)| first == expected && wildcard(rest, tail)),
    }
}

#[cfg(test)]
mod tests {
    use super::{EnumVisibility, VisibilityAllow, pattern_matches};
    use crate::project::EnumConstant;
    use groovylint_syntax::ast::ImportDecl;
    use groovylint_syntax::parser::parse;

    fn constant(module: &str, package: Option<&str>) -> EnumConstant {
        EnumConstant {
            name: "Y".to_string(),
            enum_name: "YesOrNoEnum".to_string(),
            fqn: format!("{}.YesOrNoEnum", package.unwrap_or_default()),
            module: module.to_string(),
            package: package.map(ToString::to_string),
        }
    }

    fn imports(source: &str) -> Vec<ImportDecl> {
        parse(source).expect("source should parse").script.imports
    }

    #[test]
    fn pattern_does_not_cross_a_module_separator() {
        assert!(pattern_matches("component-*", "component-utils"));
        assert!(!pattern_matches(
            "component-*",
            "component-dsl:component-dsl-domain"
        ));
        assert!(pattern_matches("claim:*domain", "claim:claim-domain"));
        assert!(pattern_matches("*", "claim"));
        assert!(!pattern_matches("*", "claim:domain"));
    }

    #[test]
    fn same_module_and_same_package_are_visible_by_default() {
        let visibility = EnumVisibility::default();
        let constant = constant("claim:claim-domain", Some("com.acme.claim"));
        assert!(visibility.allows(&constant, "claim:claim-domain", None, &[]));
        assert!(visibility.allows(&constant, "other", Some("com.acme.claim"), &[]));
        assert!(!visibility.allows(&constant, "other", Some("com.acme.other"), &[]));
    }

    #[test]
    fn explicit_and_wildcard_imports_make_a_constant_visible() {
        let visibility = EnumVisibility::default();
        let constant = constant("claim:claim-shared-models", Some("com.acme.claim"));
        let explicit = imports("import com.acme.claim.YesOrNoEnum\n");
        assert!(visibility.allows(&constant, "policy:policy-domain", None, &explicit));
        let wildcard = imports("import com.acme.claim.*\n");
        assert!(visibility.allows(&constant, "policy:policy-domain", None, &wildcard));
    }

    #[test]
    fn public_modules_and_shared_suffixes_widen_visibility() {
        let visibility = EnumVisibility {
            public_modules: vec!["component-*".to_string()],
            shared_module_suffixes: vec!["-shared-models".to_string()],
            ..EnumVisibility::default()
        };
        let public = constant("component-utils", Some("com.acme.util"));
        assert!(visibility.allows(&public, "policy:policy-domain", None, &[]));
        let shared = constant("claim:claim-shared-models", Some("com.acme.claim"));
        assert!(visibility.allows(&shared, "policy:policy-domain", None, &[]));
        let internal = constant("claim:claim-domain", Some("com.acme.claim.domain"));
        assert!(!visibility.allows(&internal, "policy:policy-domain", None, &[]));
    }

    #[test]
    fn explicit_allow_relationships_are_matched_per_use_site() {
        let visibility = EnumVisibility {
            allows: vec![VisibilityAllow {
                from: "policy:*".to_string(),
                modules: vec!["claim:claim-shared-models".to_string()],
            }],
            ..EnumVisibility::default()
        };
        let constant = constant("claim:claim-shared-models", Some("com.acme.claim"));
        assert!(visibility.allows(&constant, "policy:policy-domain", None, &[]));
        assert!(!visibility.allows(&constant, "ops:ops-domain", None, &[]));
    }
}
