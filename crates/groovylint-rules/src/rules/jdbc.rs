//! `CodeNarc` JDBC rules.
//!
//! The three reference rules share one walker: `CodeNarc` drives them through
//! `ClassReferenceAstVisitor`, which reports imports, field types, method
//! signatures, local variables, casts, constructor calls, class literals and
//! supertypes.

use groovylint_core::{Severity, Span};
use groovylint_semantics::{FactPlan, FileFacts, ReferenceKind};
use groovylint_syntax::ast::{ExprKind, Item, Script};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    AstRule, Category, DiagnosticSink, FileContext, FileRule, NodeKind, NodeMask, NodeRef, Rule,
    RuleMeta,
};

/// Which JDBC types a reference rule tracks, and the message it reports.
#[derive(Clone, Copy)]
pub struct ReferenceSpec {
    types: &'static [&'static str],
    message: &'static str,
}

impl ReferenceSpec {
    const CONNECTION: Self = Self {
        types: &["Connection"],
        message: "Direct use of java.sql.Connection is discouraged",
    };
    const RESULT_SET: Self = Self {
        types: &["ResultSet"],
        message: "Direct use of java.sql.ResultSet is discouraged",
    };
    const STATEMENT: Self = Self {
        types: &["Statement", "PreparedStatement", "CallableStatement"],
        message: "Direct use of java.sql.Statement is discouraged",
    };

    fn matches(&self, type_name: &str) -> bool {
        let simple = type_name.rsplit('.').next().unwrap_or(type_name);
        self.types.contains(&simple)
    }

    fn message(&self, type_name: &str) -> String {
        let simple = type_name.rsplit('.').next().unwrap_or(type_name);
        format!("{} ({simple})", self.message)
    }
}

/// Checks one file for references to a spec's types.
fn check_script(
    script: &Script,
    spec: ReferenceSpec,
    facts: Option<&FileFacts>,
    sink: &mut DiagnosticSink<'_>,
) {
    let is_jdbc = |path: &str| path.starts_with("java.sql.") || path.starts_with("javax.sql.");
    let imports: Vec<(&str, bool, Span)> = facts.map_or_else(
        || {
            script
                .imports
                .iter()
                .map(|import| (import.path.as_str(), import.is_static, import.span))
                .collect()
        },
        |facts| {
            facts
                .imports
                .iter()
                .map(|import| (import.path.as_str(), import.is_static, import.span))
                .collect()
        },
    );
    let shadowed = imports
        .iter()
        .any(|(path, _, _)| matched_import_path(path, spec).is_some() && !is_jdbc(path));
    let jdbc_import = imports
        .iter()
        .any(|(path, _, _)| matched_import_path(path, spec).is_some() && is_jdbc(path));

    // `CodeNarc` reports the import itself, not only its usages.
    for (path, _, span) in &imports {
        if let Some(name) = matched_import_path(path, spec)
            && (is_jdbc(path) || !shadowed)
        {
            sink.report(*span, spec.message(name));
        }
    }

    let references: Vec<(String, Span)> = if let Some(facts) = facts {
        facts
            .references
            .iter()
            .filter(|reference| {
                matches!(
                    reference.kind,
                    ReferenceKind::Extends
                        | ReferenceKind::Implements
                        | ReferenceKind::FieldType
                        | ReferenceKind::ReturnType
                        | ReferenceKind::ParamType
                        | ReferenceKind::LocalType
                        | ReferenceKind::New
                        | ReferenceKind::Cast
                        | ReferenceKind::ClassLiteral
                        | ReferenceKind::InstanceOf
                        | ReferenceKind::QualifiedName
                        | ReferenceKind::CatchType
                        | ReferenceKind::ClosureParam
                )
            })
            .map(|reference| (reference.to.clone(), reference.span))
            .collect()
    } else {
        crate::rules::types::type_references(script)
            .into_iter()
            .map(|reference| (reference.name.clone(), reference.span))
            .collect()
    };

    for (name, span) in references {
        if !spec.matches(&name) {
            continue;
        }
        if name.contains('.') && !is_jdbc(&name) {
            continue;
        }
        if !name.contains('.') && shadowed && !jdbc_import {
            continue;
        }
        sink.report(span, spec.message(&name));
    }
}

fn matched_import_path(path: &str, spec: ReferenceSpec) -> Option<&str> {
    let trimmed = path.trim_end_matches(".*");
    spec.matches(trimmed).then_some(trimmed)
}

/// Flags direct references to `java.sql.Connection`.
pub struct JdbcConnectionReferenceRule;

impl Rule for JdbcConnectionReferenceRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(
            FactPlan::CLASSES
                .union(FactPlan::IMPORTS)
                .union(FactPlan::TYPE_REFS),
        )
    }
}

impl FileRule for JdbcConnectionReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        check_script(
            context.script,
            ReferenceSpec::CONNECTION,
            context.facts,
            sink,
        );
    }
}

/// Flags direct references to `java.sql.ResultSet`.
pub struct JdbcResultSetReferenceRule;

impl Rule for JdbcResultSetReferenceRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(
            FactPlan::CLASSES
                .union(FactPlan::IMPORTS)
                .union(FactPlan::TYPE_REFS),
        )
    }
}

impl FileRule for JdbcResultSetReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        check_script(
            context.script,
            ReferenceSpec::RESULT_SET,
            context.facts,
            sink,
        );
    }
}

/// Flags direct references to `java.sql.Statement` and its subtypes.
pub struct JdbcStatementReferenceRule;

impl Rule for JdbcStatementReferenceRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(
            FactPlan::CLASSES
                .union(FactPlan::IMPORTS)
                .union(FactPlan::TYPE_REFS),
        )
    }
}

impl FileRule for JdbcStatementReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        check_script(
            context.script,
            ReferenceSpec::STATEMENT,
            context.facts,
            sink,
        );
    }
}

/// Flags `DriverManager.getConnection(...)` calls.
pub struct DirectConnectionManagementRule;

impl Rule for DirectConnectionManagementRule {}

impl AstRule for DirectConnectionManagementRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Expr(expr) = node else {
            return;
        };
        let ExprKind::Call {
            receiver: Some(receiver),
            name,
            ..
        } = &expr.kind
        else {
            return;
        };
        if name != "getConnection" {
            return;
        }
        let ExprKind::Variable(owner) = &receiver.kind else {
            return;
        };
        if owner != "DriverManager" {
            return;
        }
        sink.report(
            expr.span,
            "The application should let the container manage database connections",
        );
    }
}

/// Descriptors for JDBC rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "JdbcConnectionReference",
                "org.codenarc.rule.jdbc.JdbcConnectionReferenceRule",
                Category::Jdbc,
                Severity::Warning,
                "Checks for direct references to java.sql.Connection.",
            ),
            || RuleInstanceImpl::File(Box::new(JdbcConnectionReferenceRule)),
        ),
        descriptor(
            RuleMeta::new(
                "JdbcResultSetReference",
                "org.codenarc.rule.jdbc.JdbcResultSetReferenceRule",
                Category::Jdbc,
                Severity::Warning,
                "Checks for direct references to java.sql.ResultSet.",
            ),
            || RuleInstanceImpl::File(Box::new(JdbcResultSetReferenceRule)),
        ),
        descriptor(
            RuleMeta::new(
                "JdbcStatementReference",
                "org.codenarc.rule.jdbc.JdbcStatementReferenceRule",
                Category::Jdbc,
                Severity::Warning,
                "Checks for direct references to java.sql.Statement.",
            ),
            || RuleInstanceImpl::File(Box::new(JdbcStatementReferenceRule)),
        ),
        descriptor(
            RuleMeta::new(
                "DirectConnectionManagement",
                "org.codenarc.rule.jdbc.DirectConnectionManagementRule",
                Category::Jdbc,
                Severity::Warning,
                "Checks for DriverManager.getConnection() calls.",
            ),
            || RuleInstanceImpl::Ast(Box::new(DirectConnectionManagementRule)),
        ),
    ]
}

#[allow(dead_code)]
fn unused(_: &Item) {}
