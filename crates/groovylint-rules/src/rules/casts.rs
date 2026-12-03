//! Rules that inspect type-coercion expressions.

use groovylint_core::Severity;
use groovylint_syntax::ast::{Expr, ExprKind, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    AstRule, Category, DiagnosticSink, FileContext, NodeKind, NodeMask, NodeRef, Rule, RuleMeta,
};
use crate::rules::util::{call_with_receiver, expr_text, is_constant, string_literal, unparen};

/// Detects duplicate constant values in `[...] as Set` literals.
pub struct DuplicateSetValueRule;

impl Rule for DuplicateSetValueRule {}

impl AstRule for DuplicateSetValueRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Expr(expr) = node else {
            return;
        };
        let ExprKind::Cast {
            expr: inner,
            type_name,
        } = &expr.kind
        else {
            return;
        };
        if !type_name
            .rsplit('.')
            .next()
            .is_some_and(|name| name.ends_with("Set"))
        {
            return;
        }
        let ExprKind::List(items) = &unparen(inner).kind else {
            return;
        };

        let mut seen = Vec::new();
        for item in items {
            if !is_constant(item) {
                continue;
            }
            let text = expr_text(item, context.source.text());
            if seen.contains(&text) {
                let value = string_literal(item).unwrap_or(text);
                let message = if matches!(
                    &unparen(item).kind,
                    ExprKind::Literal(groovylint_syntax::ast::Literal::Null)
                ) {
                    "The constant value null is duplicated in the Set literal".to_string()
                } else if string_literal(item).is_some() {
                    format!("The constant value '{value}' is duplicated in the Set literal")
                } else {
                    format!("The constant value {value} is duplicated in the Set literal")
                };
                sink.report(item.span, message);
            } else {
                seen.push(text);
            }
        }
    }
}

/// Detects `Math.random() as int` / `as long`, which always yields zero.
pub struct RandomDoubleCoercedToZeroRule;

impl Rule for RandomDoubleCoercedToZeroRule {}

impl AstRule for RandomDoubleCoercedToZeroRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
            .union(NodeMask::of(NodeKind::Field))
            .union(NodeMask::of(NodeKind::Method))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Field(field) => {
                if field.init.as_ref().is_some_and(contains_math_random)
                    && field.type_name.as_deref().is_some_and(is_integral_type)
                {
                    sink.report(
                        field.span,
                        "Assigning the result of Math.random() to an integer field always results in 0",
                    );
                }
            }
            NodeRef::Method(method) => {
                if method.return_type.as_deref().is_some_and(is_integral_type)
                    && let Some(body) = &method.body
                {
                    for return_stmt in return_statements(body) {
                        if return_stmt.value.as_ref().is_some_and(contains_math_random) {
                            sink.report(
                                return_stmt.span,
                                "Returning the result of Math.random() from an integer-returning method always returns 0",
                            );
                        }
                    }
                }
            }
            NodeRef::Expr(expr) => {
                let ExprKind::Cast {
                    expr: inner,
                    type_name,
                } = &expr.kind
                else {
                    return;
                };
                let type_name = type_name.rsplit('.').next().unwrap_or(type_name);
                if !is_integral_type(type_name) {
                    return;
                }
                if call_with_receiver(unparen(inner), "Math", "random", 0).is_some() {
                    let article = if type_name.starts_with('i') {
                        "an"
                    } else {
                        "a"
                    };
                    sink.report(
                        expr.span,
                        format!(
                            "Casting the result of Math.random() to {article} {type_name} always results in 0"
                        ),
                    );
                }
            }
            _ => {}
        }
    }
}

fn is_integral_type(type_name: &str) -> bool {
    matches!(
        type_name.rsplit('.').next().unwrap_or(type_name),
        "int" | "Integer" | "long" | "Long"
    )
}

fn contains_math_random(expr: &Expr) -> bool {
    match &unparen(expr).kind {
        ExprKind::Call { .. } => call_with_receiver(expr, "Math", "random", 0).is_some(),
        ExprKind::Ternary {
            then_expr,
            else_expr,
            ..
        } => contains_math_random(then_expr) || contains_math_random(else_expr),
        _ => false,
    }
}

fn return_statements(
    block: &groovylint_syntax::ast::Block,
) -> Vec<&groovylint_syntax::ast::ReturnStmt> {
    let mut returns = Vec::new();
    for statement in &block.statements {
        collect_return_statements(statement, &mut returns);
    }
    returns
}

fn collect_return_statements<'a>(
    statement: &'a Stmt,
    returns: &mut Vec<&'a groovylint_syntax::ast::ReturnStmt>,
) {
    match statement {
        Stmt::Return(return_stmt) => returns.push(return_stmt),
        Stmt::Block(block) => {
            for statement in &block.statements {
                collect_return_statements(statement, returns);
            }
        }
        Stmt::If(branch) => {
            collect_return_statements(&branch.then_branch, returns);
            if let Some(else_branch) = &branch.else_branch {
                collect_return_statements(else_branch, returns);
            }
        }
        Stmt::While(statement) => collect_return_statements(&statement.body, returns),
        Stmt::DoWhile(statement) => collect_return_statements(&statement.body, returns),
        Stmt::For(statement) => collect_return_statements(&statement.body, returns),
        Stmt::ForEach(statement) => collect_return_statements(&statement.body, returns),
        Stmt::Try(statement) => {
            for statement in &statement.body.statements {
                collect_return_statements(statement, returns);
            }
            for catch in &statement.catches {
                for statement in &catch.body.statements {
                    collect_return_statements(statement, returns);
                }
            }
            if let Some(finally) = &statement.finally {
                for statement in &finally.statements {
                    collect_return_statements(statement, returns);
                }
            }
        }
        Stmt::Switch(statement) => {
            for case in &statement.cases {
                for statement in &case.body {
                    collect_return_statements(statement, returns);
                }
            }
        }
        Stmt::Synchronized(statement) => collect_return_statements(&statement.body, returns),
        _ => {}
    }
}

/// Descriptors for cast rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "DuplicateSetValue",
                "org.codenarc.rule.basic.DuplicateSetValueRule",
                Category::Basic,
                Severity::Warning,
                "Checks for duplicate constant values in Set literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(DuplicateSetValueRule)),
        ),
        descriptor(
            RuleMeta::new(
                "RandomDoubleCoercedToZero",
                "org.codenarc.rule.basic.RandomDoubleCoercedToZeroRule",
                Category::Basic,
                Severity::Warning,
                "Checks for coercing Math.random() to an integer.",
            ),
            || RuleInstanceImpl::Ast(Box::new(RandomDoubleCoercedToZeroRule)),
        ),
    ]
}
