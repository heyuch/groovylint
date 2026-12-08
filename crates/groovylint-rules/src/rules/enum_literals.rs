//! Reports string literals that stand in for an enum constant declared by the project.
//!
//! The check is deliberately narrow: it only looks at the shapes Groovy uses to
//! ask "is this value that code" — `==`, `!=`, `case`, `equals`/`equalsIgnoreCase`
//! and `in [...]`. A literal is reported when the project already declares an enum
//! constant with that name and the declaring enum is visible from the file (see
//! [`EnumVisibility`]).
//!
//! The project-wide constant table comes from [`ProjectIndex`]: one file cannot
//! know what the rest of the modules declare, so the index is built once per run.

use groovylint_core::Severity;
use groovylint_semantics::{EnumConstant, EnumIndex, EnumVisibility, ProjectIndexNeeds};
use groovylint_syntax::ast::{BinaryOp, Expr, ExprKind, ImportDecl, Stmt, SwitchStmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{Category, DiagnosticSink, FileContext, FileRule, Rule, RuleMeta};
use crate::rules::util::{expr_text, plain_string, shorten};
use crate::traverse::{self, AstVisitor};

/// Flags string literals compared against a value where an enum constant exists.
pub struct EnumLiteralRule;

impl Rule for EnumLiteralRule {
    fn project_index(&self) -> ProjectIndexNeeds {
        ProjectIndexNeeds::ENUMS
    }
}

impl FileRule for EnumLiteralRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let module = context
            .project
            .module_of(context.source.path())
            .unwrap_or_default();
        let mut visitor = LiteralVisitor {
            enums: &context.project.enums,
            visibility: &context.project.enum_visibility,
            module,
            package: context
                .script
                .package
                .as_ref()
                .map(|package| package.name.as_str()),
            imports: &context.script.imports,
            source: context.source.text(),
            sink,
        };
        traverse::walk_script(context.script, &mut visitor);
    }
}

struct LiteralVisitor<'a, 'b> {
    enums: &'a EnumIndex,
    visibility: &'a EnumVisibility,
    module: &'a str,
    package: Option<&'a str>,
    imports: &'a [ImportDecl],
    source: &'a str,
    sink: &'a mut DiagnosticSink<'b>,
}

impl AstVisitor for LiteralVisitor<'_, '_> {
    fn enter(&mut self, node: crate::rule::NodeRef<'_>) {
        match node {
            crate::rule::NodeRef::Expr(expr) => self.expression(expr),
            crate::rule::NodeRef::Stmt(Stmt::Switch(switch)) => self.switch(switch),
            _ => {}
        }
    }

    fn exit(&mut self, _node: crate::rule::NodeRef<'_>) {}
}

impl LiteralVisitor<'_, '_> {
    fn expression(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Binary {
                op: BinaryOp::Eq,
                left,
                right,
            } => self.comparison(left, right, "=="),
            ExprKind::Binary {
                op: BinaryOp::NotEq,
                left,
                right,
            } => self.comparison(left, right, "!="),
            ExprKind::Binary {
                op: BinaryOp::In,
                left,
                right,
            } => self.membership(left, right),
            ExprKind::Call {
                receiver: Some(receiver),
                name,
                args,
                safe: false,
            } if name == "equals" || name == "equalsIgnoreCase" => {
                self.equals(receiver, args);
            }
            _ => {}
        }
    }

    /// `left == right` and `left != right`: a literal on one side against a value.
    fn comparison(&mut self, left: &Expr, right: &Expr, operator: &str) {
        self.literal_against(left, right, operator);
        self.literal_against(right, left, operator);
    }

    /// `value in ['A', 'B']`.
    fn membership(&mut self, value: &Expr, candidates: &Expr) {
        if is_constant(value) {
            return;
        }
        if let ExprKind::List(items) = &crate::rules::util::unparen(candidates).kind {
            for item in items {
                self.report_if_constant(item, value, "in");
            }
        }
    }

    /// `value.equals('A')`: only the argument can be the literal.
    fn equals(&mut self, receiver: &Expr, args: &[Expr]) {
        if is_constant(receiver) {
            return;
        }
        for argument in args {
            self.report_if_constant(argument, receiver, "equals");
        }
    }

    /// `switch (value) { case 'A': ... }`: every case label is a comparison.
    fn switch(&mut self, switch: &SwitchStmt) {
        if is_constant(&switch.expression) {
            return;
        }
        for case in &switch.cases {
            let Some(label) = &case.label else {
                continue;
            };
            self.report_if_constant(label, &switch.expression, "case");
        }
    }

    fn literal_against(&mut self, literal: &Expr, receiver: &Expr, via: &str) {
        if is_constant(receiver) {
            return;
        }
        self.report_if_constant(literal, receiver, via);
    }

    fn report_if_constant(&mut self, candidate: &Expr, receiver: &Expr, via: &str) {
        let Some(value) = plain_string(candidate) else {
            return;
        };
        if !is_code_shaped(&value) {
            return;
        }
        let owners = self.visible_owners(&value);
        if owners.is_empty() {
            return;
        }
        let receiver = shorten(&expr_text(receiver, self.source), 48);
        let message = format!(
            "The string literal `{value}` used with `{via}` against `{receiver}` matches {}; use the enum constant instead",
            describe_owners(&owners)
        );
        let help = format!(
            "Replace `{value}` with `{}`; if the value is not one of that enum's codes, rename one side so the difference is visible",
            owners[0].display()
        );
        self.sink.report_with_help(candidate.span, message, help);
    }

    /// Constants the file may use, closest first.
    fn visible_owners(&self, value: &str) -> Vec<EnumConstant> {
        let mut owners: Vec<EnumConstant> = Vec::new();
        for constant in self.enums.constants(value) {
            if !self
                .visibility
                .allows(constant, self.module, self.package, self.imports)
            {
                continue;
            }
            if owners.iter().any(|owner| owner.fqn == constant.fqn) {
                continue;
            }
            owners.push(constant.clone());
        }
        owners.sort_by(|left, right| {
            let left_local = left.package.as_deref() == self.package;
            let right_local = right.package.as_deref() == self.package;
            right_local
                .cmp(&left_local)
                .then_with(|| left.fqn.cmp(&right.fqn))
        });
        owners
    }
}

/// A literal that is shaped like a code rather than like display text.
///
/// `Y`, `YES` and `Y_CODE` qualify; `yes`, `Y-1` and `Yes` do not. This is the
/// main precision guard: without it every message word would be a candidate.
fn is_code_shaped(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase()
        && chars.all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

fn describe_owners(owners: &[EnumConstant]) -> String {
    let shown: Vec<String> = owners
        .iter()
        .take(3)
        .map(|owner| format!("`{}`", owner.display()))
        .collect();
    let mut description = if shown.len() == 1 {
        format!("the enum constant {}", shown[0])
    } else {
        format!("the enum constants {}", shown.join(", "))
    };
    if owners.len() > 3 {
        description.push_str(" (and others)");
    }
    description
}

/// Whether the expression is a literal or a collection of literals.
fn is_constant(expr: &Expr) -> bool {
    match &crate::rules::util::unparen(expr).kind {
        ExprKind::Literal(_) => true,
        ExprKind::List(items) => items.iter().all(is_constant),
        ExprKind::Map(entries) => entries
            .iter()
            .all(|(key, value)| is_constant(key) && is_constant(value)),
        _ => false,
    }
}

/// The rule metadata and factory.
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![descriptor(
        RuleMeta::new(
            "EnumLiteral",
            "groovylint.rule.EnumLiteralRule",
            Category::Project,
            Severity::Warning,
            "Checks for string literals compared against a value where the project declares an enum constant with the same name.",
        ),
        || RuleInstanceImpl::File(Box::new(EnumLiteralRule)),
    )]
}
