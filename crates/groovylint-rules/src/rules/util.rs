//! Shared helpers for rule implementations.

use groovylint_syntax::ast::{BinaryOp, Expr, ExprKind};

use crate::rule::NodeRef;

/// Returns the source text for an expression, trimmed.
pub(crate) fn expr_text(expr: &Expr, source: &str) -> String {
    source
        .get(expr.span.range())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Removes parentheses around an expression.
pub(crate) fn unparen(mut expr: &Expr) -> &Expr {
    while let ExprKind::Paren(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

/// Returns the variable name for a simple variable expression.
pub(crate) fn variable_name(expr: &Expr) -> Option<&str> {
    match &unparen(expr).kind {
        ExprKind::Variable(name) => Some(name),
        _ => None,
    }
}

/// Returns the receiver name of a call or property access, if it is a variable.
pub(crate) fn receiver_name(expr: &Expr) -> Option<&str> {
    variable_name(expr)
}

/// Matches `receiver.method(args...)` with a variable receiver and exact arity.
pub(crate) fn call_with_receiver<'a>(
    expr: &'a Expr,
    receiver: &str,
    method: &str,
    arity: usize,
) -> Option<&'a [Expr]> {
    let ExprKind::Call {
        receiver: Some(recv),
        name,
        args,
        safe: false,
    } = &expr.kind
    else {
        return None;
    };
    if name == method && args.len() == arity && receiver_name(recv) == Some(receiver) {
        Some(args)
    } else {
        None
    }
}

/// Returns whether an expression is a literal, a collection of literals, or a
/// recognized constant such as `Boolean.TRUE`.
pub(crate) fn is_constant(expr: &Expr) -> bool {
    match &unparen(expr).kind {
        ExprKind::Literal(groovylint_syntax::ast::Literal::Regex(_)) => false,
        ExprKind::Literal(_) => true,
        ExprKind::List(items) => items.iter().all(is_constant),
        ExprKind::Map(entries) => entries
            .iter()
            .all(|(key, value)| is_constant(key) && is_constant(value)),
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => {
            matches!(variable_name(receiver), Some("Boolean"))
                && matches!(name.as_str(), "TRUE" | "FALSE")
        }
        _ => false,
    }
}

/// Returns the decoded value of a string literal, if this is one.
pub(crate) fn string_literal(expr: &Expr) -> Option<String> {
    let ExprKind::Literal(groovylint_syntax::ast::Literal::String(raw)) = &unparen(expr).kind
    else {
        return None;
    };
    decode_string(raw)
}

/// Returns the decoded value of a plain (non-interpolated) string literal.
///
/// A `GString` is also a `Literal::String` in this AST, with the interpolation
/// written as `$`; its value is assembled at runtime and cannot be compared with
/// a constant, so it is not a plain literal here.
pub(crate) fn plain_string(expr: &Expr) -> Option<String> {
    let ExprKind::Literal(groovylint_syntax::ast::Literal::String(raw)) = &unparen(expr).kind
    else {
        return None;
    };
    if raw.contains('$') {
        return None;
    }
    decode_string(raw)
}

fn decode_string(raw: &str) -> Option<String> {
    let body = if let Some(body) = raw.strip_prefix("'''") {
        body.strip_suffix("'''")?
    } else if let Some(body) = raw.strip_prefix("\"\"\"") {
        body.strip_suffix("\"\"\"")?
    } else if let Some(body) = raw.strip_prefix('\'') {
        body.strip_suffix('\'')?
    } else {
        raw.strip_prefix('"')?.strip_suffix('"')?
    };

    let mut decoded = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        match chars.next()? {
            'n' => decoded.push('\n'),
            'r' => decoded.push('\r'),
            't' => decoded.push('\t'),
            '\\' => decoded.push('\\'),
            '\'' => decoded.push('\''),
            '"' => decoded.push('"'),
            other => {
                decoded.push('\\');
                decoded.push(other);
            }
        }
    }
    Some(decoded)
}

/// Shortens text for a diagnostic, on a character boundary.
pub(crate) fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut shortened: String = text.chars().take(limit.saturating_sub(3)).collect();
    shortened.push_str("...");
    shortened
}

/// Returns whether a binary expression uses a comparison operator.
pub(crate) fn is_comparison(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

/// Returns whether an annotation list contains a simple or qualified name.
pub(crate) fn has_annotation(annotations: &[String], name: &str) -> bool {
    annotations
        .iter()
        .any(|annotation| annotation == name || annotation.ends_with(&format!(".{name}")))
}

/// Tracks the current class name during a single AST traversal.
#[derive(Default)]
pub(crate) struct ClassStack {
    names: Vec<String>,
}

impl ClassStack {
    pub(crate) fn enter(&mut self, node: NodeRef<'_>) {
        if let NodeRef::Class(class) = node {
            self.names.push(class.name.clone());
        }
    }

    pub(crate) fn exit(&mut self, node: NodeRef<'_>) {
        if matches!(node, NodeRef::Class(_)) {
            self.names.pop();
        }
    }

    pub(crate) fn push(&mut self, name: &str) {
        self.names.push(name.to_string());
    }

    pub(crate) fn pop(&mut self) {
        self.names.pop();
    }

    pub(crate) fn depth(&self) -> usize {
        self.names.len()
    }

    pub(crate) fn current(&self) -> &str {
        self.names.last().map_or("null", String::as_str)
    }
}

/// Matches the file-name patterns `CodeNarc` treats as test sources.
pub(crate) fn is_test_file(path: &str) -> bool {
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    let Some(stem) = name.strip_suffix(".groovy") else {
        return false;
    };
    stem.ends_with("Test")
        || stem.ends_with("Tests")
        || stem.ends_with("TestCase")
        || stem.ends_with("Spec")
}

/// Tracks whether traversal is inside a `finally` block.
#[derive(Default)]
pub(crate) struct FinallyDepth {
    depth: usize,
}

impl FinallyDepth {
    pub(crate) fn enter(&mut self, node: NodeRef<'_>) {
        if matches!(node, NodeRef::Finally(_)) {
            self.depth += 1;
        }
    }

    pub(crate) fn exit(&mut self, node: NodeRef<'_>) {
        if matches!(node, NodeRef::Finally(_)) {
            self.depth = self.depth.saturating_sub(1);
        }
    }

    pub(crate) fn is_inside(&self) -> bool {
        self.depth > 0
    }
}

/// Returns the simple name of a possibly qualified type name.
pub(crate) fn simple_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// Returns whether a class declaration is serializable.
pub(crate) fn is_serializable(class: &groovylint_syntax::ast::ClassDecl) -> bool {
    class
        .implements
        .iter()
        .chain(class.extends.iter())
        .any(|name| simple_name(name) == "Serializable")
}

/// Returns the first line of a run of annotations ending at `line`.
///
/// `CodeNarc` reports class-level findings at the first annotation line, because
/// Groovy's `ClassNode.lineNumber` includes them.
pub(crate) fn first_annotation_line(context: &crate::rule::FileContext<'_>, line: usize) -> usize {
    let mut first = line;
    while first > 1 {
        let Some(text) = context.source.line_text(first - 1) else {
            break;
        };
        if !text.trim_start().starts_with('@') {
            break;
        }
        first -= 1;
    }
    first
}
