#![allow(clippy::needless_raw_string_hashes)]

//! End-to-end tests for the project-wide rules (`EnumLiteral`, `I18nText`).

use std::path::PathBuf;
use std::sync::Arc;

use groovylint_core::{Diagnostic, SourceFile};
use groovylint_rules::{Engine, RuleEntry, RuleRegistry};
use groovylint_semantics::{
    EnumVisibility, FileSymbols, ProjectIndex, ProjectIndexNeeds, VisibilityAllow, collect,
};
use groovylint_syntax::parser::parse;

struct Source<'a> {
    path: &'a str,
    module: &'a str,
    text: &'a str,
}

fn symbols(sources: &[Source<'_>]) -> Vec<FileSymbols> {
    let mut files = Vec::new();
    for source in sources {
        let parsed = parse(source.text).expect("source should parse");
        let facts = collect(
            PathBuf::from(source.path).as_path(),
            source.module,
            &parsed.script,
        );
        files.push(facts.symbols());
    }
    files
}

fn index(sources: &[Source<'_>], needs: ProjectIndexNeeds) -> ProjectIndex {
    ProjectIndex::from_symbols(&symbols(sources), needs)
}

fn lint(
    source: &str,
    path: &str,
    index: ProjectIndex,
    rules: &[(&str, &[(&str, &str)])],
) -> Vec<Diagnostic> {
    let registry = RuleRegistry::builtin();
    let entries: Vec<RuleEntry> = rules
        .iter()
        .map(|(id, properties)| {
            let mut entry = RuleEntry::new(*id);
            for (key, value) in *properties {
                entry
                    .properties
                    .insert((*key).to_string(), (*value).to_string());
            }
            entry
        })
        .collect();
    let engine = Engine::from_entries(&registry, &entries).with_project_index(Arc::new(index));
    let source_file = SourceFile::new(path, source);
    let parsed = parse(source).expect("source should parse");
    engine.lint(&source_file, &parsed)
}

fn messages(diagnostics: &[Diagnostic]) -> Vec<&str> {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect()
}

fn enum_index() -> ProjectIndex {
    index(
        &[
            Source {
                path: "claim/src/YesOrNoEnum.groovy",
                module: "claim",
                text: "package com.acme.model\n\nenum YesOrNoEnum {\n    Y,\n    N\n}\n",
            },
            Source {
                path: "claim/src/Order.groovy",
                module: "claim",
                text: "package com.acme.model\n\nclass Order {\n    String yesOrNo\n}\n",
            },
        ],
        ProjectIndexNeeds::ENUMS,
    )
}

#[test]
fn enum_literal_reports_every_comparison_shape() {
    let source = r#"
package com.acme.model

class Service {
    void run(Order order) {
        if (order.yesOrNo == 'Y') { }
        if ('N' != order.yesOrNo) { }
        switch (order.yesOrNo) {
            case 'Y': break
            default: break
        }
        if (order.yesOrNo.equals('N')) { }
        if (order.yesOrNo in ['Y', 'N']) { }
    }
}
"#;
    let diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        enum_index(),
        &[("EnumLiteral", &[])],
    );
    assert_eq!(diagnostics.len(), 6, "{:?}", messages(&diagnostics));
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.rule == "EnumLiteral")
    );
    assert!(
        messages(&diagnostics)
            .iter()
            .any(|message| message.contains("YesOrNoEnum.Y"))
    );
}

#[test]
fn enum_literal_ignores_text_and_unknown_names() {
    let source = r#"
package com.acme.model

class Service {
    void run(Order order) {
        if (order.yesOrNo == 'yes') { }
        if (order.yesOrNo == 'UNKNOWN_CODE') { }
        if (order.yesOrNo == "$value") { }
        if ('Y' == 'N') { }
    }
}
"#;
    let diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        enum_index(),
        &[("EnumLiteral", &[])],
    );
    assert!(diagnostics.is_empty(), "{:?}", messages(&diagnostics));
}

#[test]
fn enum_literal_respects_module_visibility() {
    let sources = [
        Source {
            path: "claim/claim-shared-models/src/BillingMode.groovy",
            module: "claim:claim-shared-models",
            text: "package com.acme.billing\n\nenum BillingMode {\n    MONTHLY\n}\n",
        },
        Source {
            path: "policy/policy-domain/src/Service.groovy",
            module: "policy:policy-domain",
            text: "package com.acme.policy\n\nclass Service {\n    void run(String mode) {\n        if (mode == 'MONTHLY') { }\n    }\n}\n",
        },
    ];
    let sources_slice = &sources;
    let default_index = index(sources_slice, ProjectIndexNeeds::ENUMS);
    let diagnostics = lint(
        sources[1].text,
        "policy/policy-domain/src/Service.groovy",
        default_index,
        &[("EnumLiteral", &[])],
    );
    assert!(diagnostics.is_empty(), "{:?}", messages(&diagnostics));

    let shared =
        index(sources_slice, ProjectIndexNeeds::ENUMS).with_enum_visibility(EnumVisibility {
            shared_module_suffixes: vec!["-shared-models".to_string()],
            ..EnumVisibility::default()
        });
    let diagnostics = lint(
        sources[1].text,
        "policy/policy-domain/src/Service.groovy",
        shared,
        &[("EnumLiteral", &[])],
    );
    assert_eq!(diagnostics.len(), 1, "{:?}", messages(&diagnostics));
}

#[test]
fn enum_literal_uses_public_modules_and_explicit_allow_rules() {
    let sources = [
        Source {
            path: "component-utils/src/YesOrNoEnum.groovy",
            module: "component-utils",
            text: "package com.acme.model\n\nenum YesOrNoEnum {\n    Y\n}\n",
        },
        Source {
            path: "billing/src/BillingMode.groovy",
            module: "billing",
            text: "package com.acme.billing\n\nenum BillingMode {\n    MONTHLY\n}\n",
        },
        Source {
            path: "claim/src/Service.groovy",
            module: "claim",
            text: "package com.acme.claim\n\nclass Service {\n    void run(String mode) {\n        if (mode == 'MONTHLY') { }\n    }\n}\n",
        },
    ];

    let public = index(&sources, ProjectIndexNeeds::ENUMS).with_enum_visibility(EnumVisibility {
        public_modules: vec!["component-*".to_string()],
        ..EnumVisibility::default()
    });
    let public_source = "package com.acme.claim\n\nclass Service {\n    void run(String yesOrNo) {\n        if (yesOrNo == 'Y') { }\n    }\n}\n";
    let diagnostics = lint(
        public_source,
        "claim/src/Service.groovy",
        public,
        &[("EnumLiteral", &[])],
    );
    assert_eq!(diagnostics.len(), 1, "{:?}", messages(&diagnostics));

    let allowed = index(&sources, ProjectIndexNeeds::ENUMS).with_enum_visibility(EnumVisibility {
        allows: vec![VisibilityAllow {
            from: "claim".to_string(),
            modules: vec!["billing".to_string()],
        }],
        ..EnumVisibility::default()
    });
    let diagnostics = lint(
        sources[2].text,
        "claim/src/Service.groovy",
        allowed,
        &[("EnumLiteral", &[])],
    );
    assert_eq!(diagnostics.len(), 1, "{:?}", messages(&diagnostics));
}

fn i18n_index() -> ProjectIndex {
    index(
        &[
            Source {
                path: "component-exception/src/Panic.groovy",
                module: "component-exception",
                text: r#"
package com.acme.exception

class Panic {
    @I18nText
    static String getMessage(String key) { key }

    static void noAuth(@I18nText String msg) { }

    static void businessError(String code, @I18nText String msg) { }

    static void fail(@I18nText String msg = "Failed") { }
}
"#,
            },
            Source {
                path: "component-exception/src/BizException.groovy",
                module: "component-exception",
                text: r#"
package com.acme.exception

class BizException {
    BizException(String code, @I18nText String msg) { }
}
"#,
            },
        ],
        ProjectIndexNeeds::I18N,
    )
}

#[test]
fn i18n_reports_raw_literals_and_accepts_producers() {
    let source = r#"
package com.acme.claim

import com.acme.exception.Panic
import com.acme.exception.BizException

class Service {
    void run() {
        Panic.noAuth('Please log in')
        Panic.noAuth(Panic.getMessage('login.required'))
        Panic.businessError('E001', 'raw text')
        Panic.businessError('E001', Panic.getMessage('x'))
        new BizException('E002', 'raw text')
    }
}
"#;
    let diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        i18n_index(),
        &[("I18nText", &[])],
    );
    assert_eq!(diagnostics.len(), 3, "{:?}", messages(&diagnostics));
}

#[test]
fn i18n_tracks_locals_and_combinations() {
    let source = r#"
package com.acme.claim

import com.acme.exception.Panic

class Service {
    void run() {
        def localized = Panic.getMessage('login.required')
        Panic.noAuth(localized)
        def prefix = localized + Panic.getMessage('suffix')
        Panic.noAuth(prefix)
        def raw = 'raw'
        Panic.noAuth(raw)
        Panic.noAuth(localized + ' raw suffix')
        Panic.noAuth(flag ? Panic.getMessage('a') : 'b')
    }
}
"#;
    let diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        i18n_index(),
        &[("I18nText", &[])],
    );
    assert_eq!(diagnostics.len(), 3, "{:?}", messages(&diagnostics));
}

#[test]
fn i18n_strict_mode_reports_unannotated_string_producers() {
    let sources = [
        Source {
            path: "component-utils/src/Texts.groovy",
            module: "component-utils",
            text: "package com.acme.text\n\nclass Texts {\n    static String describe(String code) { code }\n}\n",
        },
        Source {
            path: "component-exception/src/Panic.groovy",
            module: "component-exception",
            text: "package com.acme.exception\n\nclass Panic {\n    static void noAuth(@I18nText String msg) { }\n}\n",
        },
    ];
    let source = r#"
package com.acme.claim

import com.acme.exception.Panic
import com.acme.text.Texts

class Service {
    void run(String code) {
        Panic.noAuth(Texts.describe(code))
    }
}
"#;
    let default_diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        index(&sources, ProjectIndexNeeds::I18N),
        &[("I18nText", &[])],
    );
    assert!(
        default_diagnostics.is_empty(),
        "{:?}",
        messages(&default_diagnostics)
    );

    let strict_diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        index(&sources, ProjectIndexNeeds::I18N),
        &[("I18nText", &[("strict", "true")])],
    );
    assert_eq!(
        strict_diagnostics.len(),
        1,
        "{:?}",
        messages(&strict_diagnostics)
    );
    assert!(messages(&strict_diagnostics)[0].contains("unknown origin"));
}

#[test]
fn i18n_reports_raw_parameter_defaults() {
    let source = r#"
package com.acme.exception

class Panic {
    static void fail(@I18nText String msg = "Failed") { }
    static void ok(@I18nText String msg = null) { }
}
"#;
    let diagnostics = lint(
        source,
        "component-exception/src/Panic.groovy",
        ProjectIndex::default(),
        &[("I18nText", &[])],
    );
    assert_eq!(diagnostics.len(), 1, "{:?}", messages(&diagnostics));
}

#[test]
fn i18n_is_silent_without_a_project_index() {
    let source = r#"
package com.acme.claim

class Service {
    void run() {
        Panic.noAuth('raw')
    }
}
"#;
    let diagnostics = lint(
        source,
        "claim/src/Service.groovy",
        ProjectIndex::default(),
        &[("I18nText", &[])],
    );
    assert!(diagnostics.is_empty(), "{:?}", messages(&diagnostics));
}
