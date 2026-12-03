//! `CodeNarc` rules that report redundant code.

use groovylint_core::Severity;
use groovylint_syntax::ast::{
    AssignOp, BinaryOp, ClassDecl, Expr, ExprKind, Item, Literal, MethodDecl, Stmt, UnaryOp,
};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    AstRule, Category, DiagnosticSink, FileContext, FileRule, NodeKind, NodeMask, NodeRef, Rule,
    RuleMeta, RuleProperties,
};
use crate::rules::util::{ClassStack, expr_text, is_constant, unparen, variable_name};

fn is_null(expr: &Expr) -> bool {
    matches!(&unparen(expr).kind, ExprKind::Literal(Literal::Null))
}

fn bool_literal(expr: &Expr) -> Option<bool> {
    match &unparen(expr).kind {
        ExprKind::Literal(Literal::Boolean(value)) => Some(*value),
        ExprKind::Property { receiver, name, .. } if matches!(&unparen(receiver).kind, ExprKind::Variable(value) if value == "Boolean") => {
            match name.as_str() {
                "TRUE" => Some(true),
                "FALSE" => Some(false),
                _ => None,
            }
        }
        _ => None,
    }
}

fn number_literal(expr: &Expr) -> Option<&str> {
    match &unparen(expr).kind {
        ExprKind::Literal(Literal::Number(text)) => Some(text),
        _ => None,
    }
}

fn string_literal(expr: &Expr) -> Option<&str> {
    match &unparen(expr).kind {
        ExprKind::Literal(Literal::String(text)) => Some(text),
        _ => None,
    }
}

/// Returns the property name of `receiver.name` expressions.
fn property_parts(expr: &Expr) -> Option<(&Expr, &str)> {
    let ExprKind::Property {
        receiver,
        name,
        safe: false,
    } = &unparen(expr).kind
    else {
        return None;
    };
    Some((receiver, name))
}

fn call_parts(expr: &Expr) -> Option<(&Expr, &str, &[Expr])> {
    let ExprKind::Call {
        receiver: Some(receiver),
        name,
        args,
        ..
    } = &unparen(expr).kind
    else {
        return None;
    };
    Some((receiver, name, args))
}

/// Flags `X.class` where `X` is a class name.
pub struct UnnecessaryDotClassRule;

impl Rule for UnnecessaryDotClassRule {}

impl AstRule for UnnecessaryDotClassRule {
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
        let Some((receiver, name)) = property_parts(expr) else {
            return;
        };
        if name != "class" {
            return;
        }
        let text = context.source.text();
        let receiver_text = expr_text(receiver, text);
        let is_class_name = match &unparen(receiver).kind {
            ExprKind::Variable(name) | ExprKind::Property { name, .. } => {
                name.chars().next().is_some_and(char::is_uppercase)
            }
            _ => false,
        };
        if !is_class_name {
            return;
        }
        sink.report(
            expr.span,
            format!("{receiver_text}.class can be rewritten as {receiver_text}"),
        );
    }
}

/// Flags runs of statements that repeat the same receiver.
#[derive(Default)]
pub struct UnnecessaryObjectReferencesRule {
    max_references_allowed: Option<usize>,
}

impl Rule for UnnecessaryObjectReferencesRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.max_references_allowed = match properties.get("maxReferencesAllowed") {
            None => None,
            Some(value) => Some(
                value
                    .parse()
                    .map_err(|_| "maxReferencesAllowed must be a number".to_string())?,
            ),
        };
        Ok(())
    }
}

#[allow(clippy::items_after_statements)]
impl FileRule for UnnecessaryObjectReferencesRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let limit = self.max_references_allowed.unwrap_or(5);
        let top_level: Vec<Stmt> = context
            .script
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Statement(statement) => Some(statement.clone()),
                _ => None,
            })
            .collect();
        scan_object_references(&top_level, limit, sink);
        struct Visitor<'a, 'b> {
            limit: usize,
            sink: &'a mut DiagnosticSink<'b>,
        }
        impl crate::traverse::AstVisitor for Visitor<'_, '_> {
            fn enter(&mut self, node: NodeRef<'_>) {
                if let NodeRef::Block(block) = node {
                    scan_object_references(&block.statements, self.limit, self.sink);
                }
            }
            fn exit(&mut self, _node: NodeRef<'_>) {}
        }
        crate::traverse::walk_script(context.script, &mut Visitor { limit, sink });
    }
}

fn scan_object_references(statements: &[Stmt], limit: usize, sink: &mut DiagnosticSink<'_>) {
    let mut current: Option<String> = None;
    let mut count = 0;
    for statement in statements {
        let Stmt::Expr(expr) = statement else {
            current = None;
            count = 0;
            continue;
        };
        let Some(receiver) = statement_receiver(expr) else {
            current = None;
            count = 0;
            continue;
        };
        if current.as_deref() == Some(receiver.as_str()) {
            if count == limit {
                sink.report(
                    expr.span,
                    "The code could be more concise by using a with() or identity() block",
                );
            } else {
                count += 1;
            }
        } else if receiver != "this" {
            current = Some(receiver);
            count = 1;
        } else {
            current = None;
            count = 0;
        }
    }
}

/// Returns the receiver variable of a statement that starts with one.
fn statement_receiver(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Call {
            receiver: Some(receiver),
            ..
        } => variable_name(receiver).map(ToString::to_string),
        ExprKind::Assign {
            target,
            op: AssignOp::Assign,
            ..
        } => {
            let (receiver, _) = property_parts(target)?;
            variable_name(receiver).map(ToString::to_string)
        }
        _ => None,
    }
}

/// Flags `new BigDecimal(...)` when a literal would do.
pub struct UnnecessaryBigDecimalInstantiationRule;

/// Flags `new BigInteger(...)` when a literal would do.
pub struct UnnecessaryBigIntegerInstantiationRule;

/// Flags `new Boolean(...)`.
pub struct UnnecessaryBooleanInstantiationRule;

/// Flags `new Double(...)`.
pub struct UnnecessaryDoubleInstantiationRule;

/// Flags `new Float(...)`.
pub struct UnnecessaryFloatInstantiationRule;

/// Flags `new Integer(...)`.
pub struct UnnecessaryIntegerInstantiationRule;

/// Flags `new Long(...)`.
pub struct UnnecessaryLongInstantiationRule;

/// Flags `new String(...)`.
pub struct UnnecessaryStringInstantiationRule;

impl Rule for UnnecessaryBigDecimalInstantiationRule {}
impl Rule for UnnecessaryBigIntegerInstantiationRule {}
impl Rule for UnnecessaryBooleanInstantiationRule {}
impl Rule for UnnecessaryDoubleInstantiationRule {}
impl Rule for UnnecessaryFloatInstantiationRule {}
impl Rule for UnnecessaryIntegerInstantiationRule {}
impl Rule for UnnecessaryLongInstantiationRule {}
impl Rule for UnnecessaryStringInstantiationRule {}

/// Reports `new Type(literal)` for the boxed types.
fn check_instantiation(
    node: NodeRef<'_>,
    sink: &mut DiagnosticSink<'_>,
    type_name: &str,
    message: &str,
) {
    let NodeRef::Expr(expr) = node else {
        return;
    };
    let ExprKind::New {
        type_name: created,
        args,
        ..
    } = &expr.kind
    else {
        return;
    };
    let simple = created.rsplit('.').next().unwrap_or(created);
    if simple != type_name {
        return;
    }
    if type_name == "BigDecimal" {
        if args.len() != 1 {
            return;
        }
        let decimal = match &unparen(&args[0]).kind {
            ExprKind::Literal(Literal::String(text) | Literal::Number(text)) => text.contains('.'),
            _ => false,
        };
        if !decimal {
            return;
        }
    } else {
        if args.len() != 1 {
            return;
        }
        let Some(argument) = args.first() else {
            return;
        };
        if !is_constant(argument) {
            return;
        }
    }
    sink.report(expr.span, message.to_string());
}

macro_rules! instantiation_rule {
    ($struct_name:ident, $type_name:literal, $message:literal) => {
        impl AstRule for $struct_name {
            fn interests(&self) -> NodeMask {
                NodeMask::of(NodeKind::Expr)
            }

            fn enter(
                &mut self,
                node: NodeRef<'_>,
                _context: &FileContext<'_>,
                sink: &mut DiagnosticSink<'_>,
            ) {
                check_instantiation(node, sink, $type_name, $message);
            }
        }
    };
}

instantiation_rule!(
    UnnecessaryBigDecimalInstantiationRule,
    "BigDecimal",
    "It is unnecessary to instantiate BigDecimal objects. Use a decimal literal instead"
);
instantiation_rule!(
    UnnecessaryBigIntegerInstantiationRule,
    "BigInteger",
    "It is unnecessary to instantiate BigInteger objects. Use a literal with the G suffix instead"
);
impl AstRule for UnnecessaryBooleanInstantiationRule {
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
        if let ExprKind::Call {
            receiver: Some(receiver),
            name,
            args,
            ..
        } = &expr.kind
            && name == "valueOf"
            && variable_name(receiver) == Some("Boolean")
            && args.len() == 1
            && matches!(
                &unparen(&args[0]).kind,
                ExprKind::Literal(Literal::Boolean(_))
            )
        {
            sink.report(
                expr.span,
                "Use Boolean.TRUE/Boolean.FALSE instead of Boolean.valueOf() with a literal",
            );
            return;
        }
        check_instantiation(
            node,
            sink,
            "Boolean",
            "Use Boolean.valueOf() or Boolean.TRUE/Boolean.FALSE instead of the constructor",
        );
    }
}
instantiation_rule!(
    UnnecessaryDoubleInstantiationRule,
    "Double",
    "It is unnecessary to instantiate Double objects. Use a double literal instead"
);
instantiation_rule!(
    UnnecessaryFloatInstantiationRule,
    "Float",
    "It is unnecessary to instantiate Float objects. Use a float literal instead"
);
instantiation_rule!(
    UnnecessaryIntegerInstantiationRule,
    "Integer",
    "It is unnecessary to instantiate Integer objects. Use a literal instead"
);
instantiation_rule!(
    UnnecessaryLongInstantiationRule,
    "Long",
    "It is unnecessary to instantiate Long objects. Use a literal instead"
);
instantiation_rule!(
    UnnecessaryStringInstantiationRule,
    "String",
    "Use a String literal instead of calling the String constructor"
);

/// Flags an `else` branch after an `if` chain where every branch returns.
#[derive(Default)]
pub struct UnnecessaryElseStatementRule {
    visited: std::collections::BTreeSet<(usize, usize)>,
}

impl Rule for UnnecessaryElseStatementRule {}

impl AstRule for UnnecessaryElseStatementRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::If).union(NodeMask::of(NodeKind::Script))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Script(_)) {
            self.visited.clear();
            return;
        }
        let NodeRef::Stmt(Stmt::If(if_stmt)) = node else {
            return;
        };
        if self
            .visited
            .contains(&(if_stmt.span.start, if_stmt.span.end))
        {
            return;
        }

        let mut chain = Vec::new();
        let mut current = if_stmt;
        let final_else = loop {
            chain.push((current.span.start, current.span.end));
            match current.else_branch.as_deref() {
                Some(Stmt::If(next)) => current = next,
                _ => break current.else_branch.as_deref(),
            }
        };
        self.visited.extend(chain);
        let Some(final_else) = final_else else {
            return;
        };
        if final_else.is_empty_block() {
            return;
        }
        let mut current = if_stmt;
        loop {
            if !all_branches_return(&current.then_branch) {
                return;
            }
            match current.else_branch.as_deref() {
                Some(Stmt::If(next)) => current = next,
                _ => break,
            }
        }
        sink.report(
            final_else.span(),
            "When an if statement block ends with a return statement the else is unnecessary",
        );
    }
}

fn all_branches_return(statement: &Stmt) -> bool {
    match statement {
        Stmt::Return(_) => true,
        Stmt::Block(block) => block.statements.iter().any(all_branches_return),
        Stmt::If(if_stmt) => if_stmt.else_branch.as_deref().is_some_and(|else_branch| {
            all_branches_return(&if_stmt.then_branch) && all_branches_return(else_branch)
        }),
        _ => false,
    }
}

/// Flags `if` statements that only return `true`/`false`.
pub struct UnnecessaryIfStatementRule;

impl Rule for UnnecessaryIfStatementRule {}

impl FileRule for UnnecessaryIfStatementRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        struct Visitor<'a, 'b> {
            sink: &'a mut DiagnosticSink<'b>,
        }
        impl crate::traverse::AstVisitor for Visitor<'_, '_> {
            fn enter(&mut self, node: NodeRef<'_>) {
                if let NodeRef::Block(block) = node {
                    check_if_block(&block.statements, self.sink);
                }
            }
            fn exit(&mut self, _node: NodeRef<'_>) {}
        }
        let top_level: Vec<Stmt> = context
            .script
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Statement(statement) => Some(statement.clone()),
                _ => None,
            })
            .collect();
        check_if_block(&top_level, sink);
        crate::traverse::walk_script(context.script, &mut Visitor { sink });
    }
}

fn check_if_block(statements: &[Stmt], sink: &mut DiagnosticSink<'_>) {
    for (index, statement) in statements.iter().enumerate() {
        let Stmt::If(if_stmt) = statement else {
            continue;
        };
        let is_last = index + 1 == statements.len();
        if let Some(else_branch) = &if_stmt.else_branch {
            let then_true = expression_constant(&if_stmt.then_branch, true);
            let then_false = expression_constant(&if_stmt.then_branch, false);
            let else_true = expression_constant(else_branch, true);
            let else_false = expression_constant(else_branch, false);
            if (then_true && else_false) || (then_false && else_true) {
                sink.report(
                    if_stmt.span,
                    "The if and else blocks implicitly return true/false",
                );
                continue;
            }
        }
        if is_last {
            continue;
        }
        if is_constant_statement(&if_stmt.then_branch) {
            sink.report(if_stmt.span, "The if block is a constant or literal");
        }
        if let Some(else_branch) = &if_stmt.else_branch
            && is_constant_statement(else_branch)
        {
            sink.report(
                else_branch.span(),
                "The else block is a constant or literal",
            );
        }
    }
}

fn is_constant_statement(statement: &Stmt) -> bool {
    match statement {
        Stmt::Expr(expr) => is_constant(expr),
        Stmt::Block(block) => {
            matches!(block.statements.as_slice(), [Stmt::Expr(expr)] if is_constant(expr))
        }
        _ => false,
    }
}

fn expression_value(statement: &Stmt) -> Option<&Expr> {
    match statement {
        Stmt::Expr(expr) => Some(expr),
        Stmt::Return(return_stmt) => return_stmt.value.as_ref(),
        Stmt::Block(block) => match block.statements.as_slice() {
            [statement] => expression_value(statement),
            _ => None,
        },
        _ => None,
    }
}

fn expression_constant(statement: &Stmt, value: bool) -> bool {
    expression_value(statement).and_then(bool_constant) == Some(value)
}

/// The value of a boolean literal or of `Boolean.TRUE` / `Boolean.FALSE`.
fn bool_constant(expr: &Expr) -> Option<bool> {
    if let Some(flag) = bool_literal(expr) {
        return Some(flag);
    }
    let ExprKind::Property {
        receiver,
        name,
        safe: false,
    } = &unparen(expr).kind
    else {
        return None;
    };
    if variable_name(receiver) != Some("Boolean") {
        return None;
    }
    match name.as_str() {
        "TRUE" => Some(true),
        "FALSE" => Some(false),
        _ => None,
    }
}

/// Flags fully-qualified references to classes Groovy imports by default.
pub struct UnnecessaryPackageReferenceRule;

impl Rule for UnnecessaryPackageReferenceRule {}

impl FileRule for UnnecessaryPackageReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let mut imported = Vec::new();
        let mut star_packages = Vec::new();
        for import in &context.script.imports {
            if import.path.ends_with('*') {
                star_packages.push(
                    import
                        .path
                        .trim_end_matches('*')
                        .trim_end_matches('.')
                        .to_string(),
                );
            } else {
                imported.push(import.path.clone());
            }
        }

        for reference in crate::rules::types::type_references(context.script) {
            let name = &reference.name;
            let package = name.rsplit_once('.').map(|(package, _)| package);
            let redundant = (name != "java.lang.Object" && is_auto_imported(name))
                || imported.iter().any(|candidate| candidate == name)
                || package
                    .is_some_and(|package| star_packages.iter().any(|starred| starred == package));
            if !redundant {
                continue;
            }
            sink.report(
                reference.span,
                format!("Specifying the package name is not necessary for {name}"),
            );
        }
    }
}

/// Returns whether a fully qualified name is imported by default in Groovy.
fn is_auto_imported(name: &str) -> bool {
    const PACKAGES: &[&str] = &[
        "java.lang",
        "java.io",
        "java.net",
        "java.util",
        "groovy.lang",
        "groovy.util",
    ];
    const CLASSES: &[&str] = &["java.math.BigDecimal", "java.math.BigInteger"];
    name.rsplit_once('.')
        .is_some_and(|(package, _)| PACKAGES.contains(&package))
        || CLASSES.contains(&name)
}

/// Flags the `public` modifier on classes and methods.
pub struct UnnecessaryPublicModifierRule;

impl Rule for UnnecessaryPublicModifierRule {}

impl AstRule for UnnecessaryPublicModifierRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class).union(NodeMask::of(NodeKind::Method))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let (has_public, span) = match node {
            NodeRef::Class(class) => (class.is_public, class.span),
            NodeRef::Method(method) => {
                if !method.return_type_arguments.is_empty() {
                    return;
                }
                (method.is_public, method.span)
            }
            _ => return,
        };
        if !has_public {
            return;
        }
        // The declaration span starts at the keyword, so the modifier is only
        // visible on the declaration line.
        let line = context.source.line_col(span.start).line;
        let Some(text) = context.source.line_text(line) else {
            return;
        };
        let Some((_, after_public)) = text.split_once("public") else {
            return;
        };
        if after_public.trim_start().starts_with('<') {
            return;
        }
        sink.report(span, "The 'public' modifier is not required here");
    }
}

/// Flags `final` on private methods.
pub struct UnnecessaryFinalOnPrivateMethodRule;

impl Rule for UnnecessaryFinalOnPrivateMethodRule {}

impl AstRule for UnnecessaryFinalOnPrivateMethodRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Method(method) = node else {
            return;
        };
        if !method.is_private || !method.is_final {
            return;
        }
        let Some(text) = context.source.text().get(method.span.range()) else {
            return;
        };
        if !text.contains("final") {
            return;
        }
        sink.report(
            method.span,
            "A private method is marked final. Private methods cannot be overridden",
        );
    }
}

/// Flags self assignments.
pub struct UnnecessarySelfAssignmentRule;

impl Rule for UnnecessarySelfAssignmentRule {}

impl AstRule for UnnecessarySelfAssignmentRule {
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
        let ExprKind::Assign {
            target,
            op: AssignOp::Assign,
            value,
        } = &expr.kind
        else {
            return;
        };
        let text = context.source.text();
        if expr_text(target, text) != expr_text(value, text) {
            return;
        }
        sink.report(expr.span, "Self-assignment is pointless");
    }
}

/// Flags `!x instanceof Type` style checks.
pub struct UnnecessaryInstanceOfCheckRule;

impl Rule for UnnecessaryInstanceOfCheckRule {}

impl AstRule for UnnecessaryInstanceOfCheckRule {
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
        let ExprKind::Binary {
            op: BinaryOp::InstanceOf,
            left,
            ..
        } = &expr.kind
        else {
            return;
        };
        if !matches!(
            unparen(left).kind,
            ExprKind::Unary { .. } | ExprKind::Binary { .. }
        ) {
            return;
        }
        sink.report(
            expr.span,
            "The result of the expression on the left of instanceof is always a boolean",
        );
    }
}

/// Flags `% 1`.
pub struct UnnecessaryModOneRule;

impl Rule for UnnecessaryModOneRule {}

impl AstRule for UnnecessaryModOneRule {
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
        let ExprKind::Binary {
            op: BinaryOp::Mod,
            right,
            ..
        } = &expr.kind
        else {
            return;
        };
        if number_literal(right) != Some("1") {
            return;
        }
        sink.report(
            expr.span,
            "Any expression mod 1 is always zero, which is probably an error",
        );
    }
}

/// Flags `substring(0)`.
pub struct UnnecessaryCallToSubstringRule;

impl Rule for UnnecessaryCallToSubstringRule {}

impl AstRule for UnnecessaryCallToSubstringRule {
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
        let ExprKind::Call { name, args, .. } = &expr.kind else {
            return;
        };
        if name != "substring" || args.len() != 1 {
            return;
        }
        if number_literal(&args[0]) != Some("0") {
            return;
        }
        sink.report(
            expr.span,
            "Calling String.substring(0) always returns the original string",
        );
    }
}

/// Flags `c.containsAll(c)` and `c.retainAll(c)`.
pub struct UnnecessaryCollectionCallRule;

impl Rule for UnnecessaryCollectionCallRule {}

impl AstRule for UnnecessaryCollectionCallRule {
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
        let ExprKind::Call {
            receiver: Some(receiver),
            name,
            args,
            ..
        } = &expr.kind
        else {
            return;
        };
        if !matches!(name.as_str(), "containsAll" | "retainAll") || args.len() != 1 {
            return;
        }
        let text = context.source.text();
        if expr_text(receiver, text) != expr_text(&args[0], text) {
            return;
        }
        sink.report(
            expr.span,
            format!("The call to {name} on the collection itself is useless"),
        );
    }
}

/// Flags safe navigation on constants.
pub struct UnnecessarySafeNavigationOperatorRule;

impl Rule for UnnecessarySafeNavigationOperatorRule {}

impl AstRule for UnnecessarySafeNavigationOperatorRule {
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
        let (ExprKind::Property {
            receiver,
            safe: true,
            ..
        }
        | ExprKind::Call {
            receiver: Some(receiver),
            safe: true,
            ..
        }) = &expr.kind
        else {
            return;
        };
        if is_null(receiver) || !constant_receiver(receiver) {
            return;
        }
        sink.report(
            expr.span,
            "The safe navigation operator is applied to a constant, which can never be null",
        );
    }
}

fn constant_receiver(expr: &Expr) -> bool {
    match &unparen(expr).kind {
        ExprKind::List(_) | ExprKind::Map(_) | ExprKind::This | ExprKind::Super => true,
        ExprKind::New { args, .. } => args.iter().all(is_constant),
        _ => is_constant(expr),
    }
}

/// Flags `x && true`, `x || false` and `!true`.
pub struct UnnecessaryBooleanExpressionRule;

impl Rule for UnnecessaryBooleanExpressionRule {}

impl AstRule for UnnecessaryBooleanExpressionRule {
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
        // CodeNarc reports `x && <constant>` and `x || <constant>` whichever
        // constant it is, on both sides.
        let redundant = match &expr.kind {
            ExprKind::Binary {
                op: BinaryOp::And | BinaryOp::Or,
                left,
                right,
            } => boolean_constant(left) || boolean_constant(right),
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => boolean_constant(operand),
            _ => false,
        };
        if !redundant {
            return;
        }
        sink.report(expr.span, "The boolean expression is unnecessary");
    }
}

fn boolean_constant(expr: &Expr) -> bool {
    is_constant(expr) || matches!(&unparen(expr).kind, ExprKind::List(_) | ExprKind::Map(_))
}

/// Flags `'' + x`.
pub struct AddEmptyStringRule;

impl Rule for AddEmptyStringRule {}

impl AstRule for AddEmptyStringRule {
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
        let ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            ..
        } = &expr.kind
        else {
            return;
        };
        if string_literal(left)
            .is_none_or(|text| !text.trim_matches('"').trim_matches('\'').is_empty())
        {
            return;
        }
        sink.report(
            expr.span,
            "Adding an empty string is not necessary to convert a value to a String",
        );
    }
}

/// Flags concatenation of two literals.
pub struct ConsecutiveStringConcatenationRule;

impl Rule for ConsecutiveStringConcatenationRule {}

impl AstRule for ConsecutiveStringConcatenationRule {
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
        let ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            right,
        } = &expr.kind
        else {
            return;
        };
        if string_literal(left).is_none()
            || (string_literal(right).is_none() && number_literal(right).is_none())
        {
            return;
        }
        let left_text = string_literal(left).unwrap_or_default();
        let right_text = string_literal(right).unwrap_or_default();
        let multiline = left_text.contains('\n') || right_text.contains('\n');
        if !multiline
            && context.source.line_col(left.span.start).line
                != context.source.line_col(right.span.start).line
        {
            return;
        }
        sink.report(
            expr.span,
            "The two literals can be concatenated into one constant",
        );
    }
}

/// Flags chained `append` calls with literal arguments.
pub struct ConsecutiveLiteralAppendsRule;

impl Rule for ConsecutiveLiteralAppendsRule {}

impl AstRule for ConsecutiveLiteralAppendsRule {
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
        if name != "append" {
            return;
        }
        let ExprKind::Call {
            name: inner_name,
            args,
            ..
        } = &unparen(receiver).kind
        else {
            return;
        };
        if inner_name != "append" || args.is_empty() || !args.iter().all(is_constant) {
            return;
        }
        sink.report(
            expr.span,
            "Consecutive literal append calls can be combined into one call",
        );
    }
}

/// Flags `new X().getClass()`.
pub struct UnnecessaryInstantiationToGetClassRule;

impl Rule for UnnecessaryInstantiationToGetClassRule {}

impl AstRule for UnnecessaryInstantiationToGetClassRule {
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
            args,
            ..
        } = &expr.kind
        else {
            return;
        };
        if name != "getClass"
            || !args.is_empty()
            || !matches!(unparen(receiver).kind, ExprKind::New { .. })
        {
            return;
        }
        sink.report(
            expr.span,
            "Avoid instantiating an object just to call getClass() on it; use the .class literal",
        );
    }
}

/// Flags `x != null && x.foo` that could use the safe navigation operator.
pub struct UnnecessaryNullCheckRule;

impl Rule for UnnecessaryNullCheckRule {}

impl AstRule for UnnecessaryNullCheckRule {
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
        // `this == null` and `super == null` are decidable at compile time.
        if let Some(reference) = self_reference_null_check(expr) {
            sink.report(
                expr.span,
                format!("Testing the {reference} reference for null is pointless"),
            );
            return;
        }
        let ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } = &expr.kind
        else {
            return;
        };
        let source = context.source.text();
        let redundant = match null_check_target(left) {
            Some(target) => dereferences(right, target),
            None => match null_check_target(right) {
                Some(target) => dereferences(left, target),
                None => false,
            },
        };
        if !redundant {
            return;
        }
        sink.report(
            expr.span,
            "The null check can be simplified using the safe navigation operator",
        );
        let _ = source;
    }
}

/// The reference (`this` or `super`) when the expression compares it with null.
fn self_reference_null_check(expr: &Expr) -> Option<&'static str> {
    let ExprKind::Binary { op, left, right } = &expr.kind else {
        return None;
    };
    let compares_null = matches!(op, BinaryOp::Eq | BinaryOp::NotEq);
    if !compares_null {
        return None;
    }
    for (side, other) in [(left, right), (right, left)] {
        if !matches!(&unparen(other).kind, ExprKind::Literal(Literal::Null)) {
            continue;
        }
        match &unparen(side).kind {
            ExprKind::This => return Some("this"),
            ExprKind::Super => return Some("super"),
            _ => {}
        }
    }
    None
}

/// Returns the variable name of a `x != null` check.
fn null_check_target(expr: &Expr) -> Option<&str> {
    let ExprKind::Binary {
        op: BinaryOp::NotEq,
        left,
        right,
    } = &unparen(expr).kind
    else {
        return None;
    };
    if is_null(right) {
        return variable_name(left);
    }
    if is_null(left) {
        return variable_name(right);
    }
    None
}

/// Returns whether an expression dereferences a variable.
fn dereferences(expr: &Expr, name: &str) -> bool {
    match &unparen(expr).kind {
        ExprKind::Property { receiver, .. }
        | ExprKind::Call {
            receiver: Some(receiver),
            ..
        } => variable_name(receiver) == Some(name),
        _ => false,
    }
}

/// Flags `x != null && x instanceof Type`.
pub struct UnnecessaryNullCheckBeforeInstanceOfRule;

impl Rule for UnnecessaryNullCheckBeforeInstanceOfRule {}

impl AstRule for UnnecessaryNullCheckBeforeInstanceOfRule {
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
        // `this == null` and `super == null` are decidable at compile time.
        if let Some(reference) = self_reference_null_check(expr) {
            sink.report(
                expr.span,
                format!("Testing the {reference} reference for null is pointless"),
            );
            return;
        }
        let ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } = &expr.kind
        else {
            return;
        };
        let (checked, instance) = if let ExprKind::Binary {
            op: BinaryOp::NotEq,
            left: checked,
            right: null,
        } = &unparen(left).kind
            && is_null(null)
            && let ExprKind::Binary {
                op: BinaryOp::InstanceOf,
                left: instance,
                ..
            } = &unparen(right).kind
        {
            (checked.as_ref(), instance.as_ref())
        } else if let ExprKind::Binary {
            op: BinaryOp::InstanceOf,
            left: instance,
            ..
        } = &unparen(left).kind
            && let ExprKind::Binary {
                op: BinaryOp::NotEq,
                left: checked,
                right: null,
            } = &unparen(right).kind
            && is_null(null)
        {
            (checked.as_ref(), instance.as_ref())
        } else {
            return;
        };
        if variable_name(checked) != variable_name(instance) {
            return;
        }
        sink.report(
            expr.span,
            "There is no need to check for null before an instanceof",
        );
    }
}

/// Flags `foo({ ... })` where the parentheses are unnecessary.
pub struct UnnecessaryParenthesesForMethodCallWithClosureRule;

impl Rule for UnnecessaryParenthesesForMethodCallWithClosureRule {}

impl AstRule for UnnecessaryParenthesesForMethodCallWithClosureRule {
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
        let ExprKind::Call { name, args, .. } = &expr.kind else {
            return;
        };
        if args.len() != 1 || !matches!(args[0].kind, ExprKind::Closure { .. }) {
            return;
        }
        let Some(text) = context.source.text().get(expr.span.range()) else {
            return;
        };
        let trimmed = text.trim_end();
        if !trimmed.contains(&format!("{name}()")) {
            return;
        }
        sink.report(
            expr.span,
            format!("The parentheses in the call to {name} can be omitted"),
        );
    }
}

fn is_boolean_condition(expr: &Expr) -> bool {
    match &unparen(expr).kind {
        ExprKind::Unary {
            op: UnaryOp::Not, ..
        } => true,
        ExprKind::Binary { op, .. } => matches!(
            op,
            BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::RegexMatch
        ),
        _ => false,
    }
}

fn same_constant(left: &Expr, right: &Expr) -> bool {
    match (&unparen(left).kind, &unparen(right).kind) {
        (ExprKind::Literal(Literal::Null), ExprKind::Literal(Literal::Null)) => true,
        (ExprKind::Literal(Literal::Boolean(left)), ExprKind::Literal(Literal::Boolean(right))) => {
            left == right
        }
        (ExprKind::Literal(Literal::Number(left)), ExprKind::Literal(Literal::Number(right))) => {
            left == right
        }
        (ExprKind::Literal(Literal::String(left)), ExprKind::Literal(Literal::String(right))) => {
            left.trim_matches('\'').trim_matches('"') == right.trim_matches('\'').trim_matches('"')
        }
        (ExprKind::Variable(left), ExprKind::Variable(right)) => left == right,
        _ => false,
    }
}

/// Flags ternaries that return booleans or repeat a branch.
pub struct UnnecessaryTernaryExpressionRule;

impl Rule for UnnecessaryTernaryExpressionRule {}

impl AstRule for UnnecessaryTernaryExpressionRule {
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
        let ExprKind::Ternary {
            is_elvis: false,
            condition,
            then_expr,
            else_expr,
        } = &expr.kind
        else {
            return;
        };
        let same = same_constant(then_expr, else_expr);
        let boolean_pair = matches!(
            (bool_literal(then_expr), bool_literal(else_expr)),
            (Some(true), Some(false)) | (Some(false), Some(true))
        );
        if same || (boolean_pair && is_boolean_condition(condition)) {
            sink.report(expr.span, "The ternary expression is unnecessary");
        }
    }
}

/// Flags `transient` on fields of classes that are not serializable.
#[derive(Default)]
pub struct UnnecessaryTransientModifierRule {
    classes: ClassStack,
    serializable: bool,
}

impl Rule for UnnecessaryTransientModifierRule {}

impl AstRule for UnnecessaryTransientModifierRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class).union(NodeMask::of(NodeKind::Field))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(class) => {
                self.classes.push(&class.name);
                self.serializable = is_serializable(class);
            }
            NodeRef::Field(field) => {
                if !field.is_transient || self.serializable {
                    return;
                }
                sink.report(
                    field.span,
                    "The field is marked transient but the class is not Serializable",
                );
            }
            _ => {}
        }
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.classes.pop();
        }
    }
}

fn is_serializable(class: &ClassDecl) -> bool {
    class
        .implements
        .iter()
        .chain(class.extends.iter())
        .any(|name| name.rsplit('.').next() == Some("Serializable"))
}

/// The modifiers that make `def` redundant, in the order `CodeNarc` reports them.
const REDUNDANT_WITH_DEF: &[&str] = &[
    "private",
    "protected",
    "public",
    "static",
    "final",
    "synchronized",
    "abstract",
    "transient",
    "volatile",
    "strictfp",
    "Object",
    "String",
    "List",
    "Map",
    "Set",
];

/// The declaration text up to its value or comment, which is what `CodeNarc` scans.
fn declaration_head<'a>(
    context: &'a FileContext<'_>,
    span: groovylint_core::Span,
) -> Option<&'a str> {
    let line = context.source.line_col(span.start).line;
    let text = context.source.line_text(line)?;
    let column = context.source.line_col(span.start).column - 1;
    let start = text
        .get(..column.min(text.len()))
        .and_then(|prefix| prefix.rfind(';'))
        .map_or(0, |semicolon| semicolon + 1);
    let mut head = text.get(start..)?.trim_start();
    if let Some(index) = head.find('=') {
        head = &head[..index];
    }
    if let Some(index) = head.find("//") {
        head = &head[..index];
    }
    Some(head)
}

/// The modifier that already says what `def` says, if the declaration has one.
fn redundant_with_def(head: &str) -> Option<&'static str> {
    if !head.split_whitespace().any(|word| word == "def") {
        return None;
    }
    REDUNDANT_WITH_DEF
        .iter()
        .copied()
        .find(|keyword| head.split_whitespace().any(|word| word == *keyword))
}

/// Flags `def` on field declarations that already carry a modifier.
pub struct UnnecessaryDefInFieldDeclarationRule;

impl Rule for UnnecessaryDefInFieldDeclarationRule {}

impl AstRule for UnnecessaryDefInFieldDeclarationRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Field)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Field(field) = node else {
            return;
        };
        let Some(head) = declaration_head(context, field.span) else {
            return;
        };
        let Some(keyword) = redundant_with_def(head) else {
            return;
        };
        sink.report(
            field.span,
            format!("The def keyword is unneeded when a field is marked {keyword}"),
        );
    }
}

/// Flags `def` on method declarations that already carry a modifier.
pub struct UnnecessaryDefInMethodDeclarationRule;

impl Rule for UnnecessaryDefInMethodDeclarationRule {}

impl AstRule for UnnecessaryDefInMethodDeclarationRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Method(method) = node else {
            return;
        };
        let Some(head) = declaration_head(context, method.span) else {
            return;
        };
        // A quoted method name or a parameter list is not part of the declaration
        // proper; CodeNarc removes both before looking for keywords.
        let stripped = remove_distracting_parts(head);
        if stripped.contains('<') {
            return;
        }
        let Some(keyword) = redundant_with_def(&stripped) else {
            if method.name.chars().next().is_some_and(char::is_uppercase)
                && stripped.split_whitespace().next() == Some("def")
                && stripped
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|word| word == method.name)
            {
                sink.report(method.span, "The def keyword is unneeded on a constructor");
            }
            return;
        };
        sink.report(
            method.span,
            format!("The def keyword is unneeded when a method is marked {keyword}"),
        );
    }
}

/// Drops quoted names, parameter lists and generics from a declaration head.
fn remove_distracting_parts(head: &str) -> String {
    let mut out = String::with_capacity(head.len());
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for character in head.chars() {
        if let Some(active) = quote {
            if character == active {
                quote = None;
                out.push(' ');
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(character),
            _ => {}
        }
    }
    out
}

/// Flags `def` on variable declarations that already carry a modifier.
pub struct UnnecessaryDefInVariableDeclarationRule;

impl Rule for UnnecessaryDefInVariableDeclarationRule {}

impl AstRule for UnnecessaryDefInVariableDeclarationRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::VarDecl)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Stmt(Stmt::VarDecl(decl)) = node else {
            return;
        };
        let Some(head) = declaration_head(context, decl.span) else {
            return;
        };
        let Some(keyword) = redundant_with_def(head) else {
            return;
        };
        sink.report(
            decl.span,
            format!("The def keyword is unneeded when a variable is marked {keyword}"),
        );
    }
}

/// Flags constructors that only call `super()` with the same arguments.
pub struct UnnecessaryOverridingMethodRule;

impl Rule for UnnecessaryOverridingMethodRule {}

impl AstRule for UnnecessaryOverridingMethodRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Method(method) = node else {
            return;
        };
        let Some(body) = &method.body else {
            return;
        };
        if body.statements.len() != 1 {
            return;
        }
        let value = match &body.statements[0] {
            Stmt::Return(return_stmt) => match return_stmt.value.as_ref() {
                Some(value) => value,
                None => return,
            },
            Stmt::Expr(expr) => expr,
            _ => return,
        };
        let ExprKind::Call {
            receiver: Some(receiver),
            name,
            args,
            ..
        } = &value.kind
        else {
            return;
        };
        if !matches!(receiver.kind, ExprKind::Super) || *name != method.name {
            return;
        }
        let forwards_arguments = args.iter().enumerate().all(|(index, arg)| {
            variable_name(arg).is_some_and(|name| {
                name == method.params[index.min(method.params.len().saturating_sub(1))].name
            })
        });
        if !forwards_arguments || args.len() != method.params.len() {
            return;
        }
        sink.report(
            method.span,
            "The overriding method merely calls the same method defined in a superclass",
        );
    }
}

/// Flags `catch` blocks that only rethrow the caught exception.
pub struct UnnecessaryCatchBlockRule;

impl Rule for UnnecessaryCatchBlockRule {}

impl AstRule for UnnecessaryCatchBlockRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Try)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Stmt(Stmt::Try(try_stmt)) = node else {
            return;
        };
        let bad: Vec<_> = try_stmt
            .catches
            .iter()
            .filter(|catch| {
                let statements = &catch.body.statements;
                if statements.len() != 1 {
                    return false;
                }
                let Stmt::Throw(throw_stmt) = &statements[0] else {
                    return false;
                };
                catch
                    .param_name
                    .as_deref()
                    .is_some_and(|name| variable_name(&throw_stmt.value) == Some(name))
            })
            .collect();
        if bad.len() != try_stmt.catches.len() {
            return;
        }
        for catch in bad {
            sink.report(
                catch.span,
                "The catch block only rethrows the exception and can be removed",
            );
        }
    }
}

/// Flags a single public no-argument constructor with an empty body.
#[derive(Default)]
pub struct UnnecessaryConstructorRule {
    ignore_annotations: bool,
}

impl Rule for UnnecessaryConstructorRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.ignore_annotations = properties
            .get("ignoreAnnotations")
            .is_some_and(|value| value == "true");
        Ok(())
    }
}

impl AstRule for UnnecessaryConstructorRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Class(class) = node else {
            return;
        };
        let constructors: Vec<&MethodDecl> = class
            .members
            .iter()
            .filter_map(|member| match member {
                Item::Method(method) if method.name == class.name => Some(method),
                _ => None,
            })
            .collect();
        if constructors.len() != 1 {
            return;
        }
        let constructor = constructors[0];
        if !constructor.params.is_empty() || constructor.is_private || constructor.is_protected {
            return;
        }
        if self.ignore_annotations && !constructor.annotations.is_empty() {
            return;
        }
        let Some(body) = &constructor.body else {
            return;
        };
        let only_super = body.statements.len() == 1
            && matches!(
                &body.statements[0],
                Stmt::Expr(expr)
                    if matches!(&expr.kind, ExprKind::Call { receiver: Some(receiver), args, .. }
                        if args.is_empty() && matches!(unparen(receiver).kind, ExprKind::Super))
            );
        if !body.statements.is_empty() && !only_super {
            return;
        }
        sink.report(
            constructor.span,
            "The constructor is not necessary and can be removed",
        );
    }
}

/// Flags `list[list.size() - 1]`.
pub struct UnnecessaryCallForLastElementRule;

impl Rule for UnnecessaryCallForLastElementRule {}

impl AstRule for UnnecessaryCallForLastElementRule {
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
        let text = context.source.text();
        let target = match &expr.kind {
            ExprKind::Index { target, index, .. } => {
                is_last_index(index, target, text).then_some(target)
            }
            ExprKind::Call {
                receiver: Some(receiver),
                name,
                args,
                ..
            } if matches!(name.as_str(), "get" | "getAt") && args.len() == 1 => {
                is_last_index(&args[0], receiver, text).then_some(receiver)
            }
            _ => None,
        };
        let Some(target) = target else {
            return;
        };
        sink.report(
            expr.span,
            format!(
                "The last element can be accessed with {}.last() or {}[-1]",
                expr_text(target, text),
                expr_text(target, text)
            ),
        );
    }
}

fn is_last_index(index: &Expr, target: &Expr, text: &str) -> bool {
    let ExprKind::Binary {
        op: BinaryOp::Sub,
        left,
        right,
    } = &unparen(index).kind
    else {
        return false;
    };
    if number_literal(right) != Some("1") {
        return false;
    }
    let left = unparen(left);
    let same_receiver = |receiver: &Expr| expr_text(receiver, text) == expr_text(target, text);
    match &left.kind {
        ExprKind::Call {
            receiver: Some(receiver),
            name,
            args,
            ..
        } => name == "size" && args.is_empty() && same_receiver(receiver),
        ExprKind::Property { receiver, name, .. } => name == "length" && same_receiver(receiver),
        _ => false,
    }
}

/// Flags casts that cannot change the value.
pub struct UnnecessaryCastRule;

impl Rule for UnnecessaryCastRule {}

impl AstRule for UnnecessaryCastRule {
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
        let ExprKind::Cast {
            expr: inner,
            type_name,
        } = &expr.kind
        else {
            return;
        };
        let target = type_name.rsplit('.').next().unwrap_or(type_name);
        let matches_literal = match &unparen(inner).kind {
            ExprKind::Literal(Literal::String(_)) => target == "String",
            ExprKind::Literal(Literal::Number(text)) => {
                let natural = if text.ends_with(['l', 'L']) {
                    "long"
                } else if text.contains(['.', 'e', 'E']) {
                    "BigDecimal"
                } else {
                    "int"
                };
                match natural {
                    "long" => matches!(target, "long" | "Long"),
                    "BigDecimal" => matches!(
                        target,
                        "BigDecimal" | "double" | "Double" | "float" | "Float"
                    ),
                    _ => matches!(target, "int" | "Integer"),
                }
            }
            ExprKind::List(_) => matches!(target, "List" | "ArrayList" | "Collection" | "Iterable"),
            ExprKind::Map(_) => matches!(target, "Map" | "HashMap" | "LinkedHashMap"),
            _ => false,
        };
        if matches_literal {
            sink.report(expr.span, format!("The cast to {target} is unnecessary"));
        }
    }
}

/// Flags a single-statement collect closure that could use the spread operator.
pub struct UnnecessaryCollectCallRule;

impl Rule for UnnecessaryCollectCallRule {}

impl AstRule for UnnecessaryCollectCallRule {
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
            receiver: Some(_),
            name,
            args,
            ..
        } = &expr.kind
        else {
            return;
        };
        if name != "collect" || args.len() != 1 {
            return;
        }
        let ExprKind::Closure { params, body, .. } = &unparen(&args[0]).kind else {
            return;
        };
        let param = params.first().map_or("it", |param| param.name.as_str());
        let [Stmt::Expr(inner)] = body.statements.as_slice() else {
            return;
        };
        let Some((receiver, _, _)) = call_parts(inner) else {
            // A property access on the closure parameter is also spreadable.
            if let ExprKind::Property { receiver, .. } = &unparen(inner).kind
                && variable_name(receiver) == Some(param)
            {
                sink.report(
                    expr.span,
                    "The call to collect could probably be rewritten as a spread expression",
                );
            }
            return;
        };
        if variable_name(receiver) == Some(param) {
            sink.report(
                expr.span,
                "The call to collect could probably be rewritten as a spread expression",
            );
        }
    }
}

/// Flags double-quoted strings without interpolation.
pub struct UnnecessaryGStringRule;

impl Rule for UnnecessaryGStringRule {}

impl AstRule for UnnecessaryGStringRule {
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
        let ExprKind::Literal(Literal::String(raw)) = &expr.kind else {
            return;
        };
        let inner = raw
            .trim_start_matches("\"\"\"")
            .trim_end_matches("\"\"\"")
            .trim_start_matches('"')
            .trim_end_matches('"');
        if raw.starts_with('"') && !raw.contains('$') && !inner.contains('\'') {
            sink.report(
                expr.span,
                "The string can be wrapped in single quotes instead of double quotes",
            );
        }
    }
}

/// Flags getter calls that could use property access.
#[derive(Default)]
pub struct UnnecessaryGetterRule {
    check_is_methods: bool,
    ignored_names: Vec<String>,
    classes: Vec<std::collections::BTreeSet<String>>,
    spock_depth: usize,
    spock_spans: std::collections::BTreeSet<(usize, usize)>,
}

impl Rule for UnnecessaryGetterRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.check_is_methods = properties
            .get("checkIsMethods")
            .is_none_or(|value| value != "false");
        self.ignored_names = properties
            .get("ignoreMethodNames")
            .map_or_else(Vec::new, |value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(ToString::to_string)
                    .collect()
            });
        Ok(())
    }
}

impl AstRule for UnnecessaryGetterRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class).union(NodeMask::of(NodeKind::Expr))
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.classes.pop();
        } else if let NodeRef::Expr(expr) = node
            && self.spock_spans.remove(&(expr.span.start, expr.span.end))
        {
            self.spock_depth = self.spock_depth.saturating_sub(1);
        }
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Class(class) = node {
            let fields = class
                .members
                .iter()
                .filter_map(|member| match member {
                    Item::Field(field) => Some(field.name.clone()),
                    _ => None,
                })
                .collect();
            self.classes.push(fields);
            return;
        }
        if self.spock_depth > 0 {
            return;
        }
        let NodeRef::Expr(expr) = node else {
            return;
        };
        let ExprKind::Call { name, args, .. } = &expr.kind else {
            return;
        };
        if matches!(name.as_str(), "Mock" | "Spy" | "Stub")
            && matches!(args.len(), 2 | 3)
            && matches!(args.last().map(unparen), Some(expr) if matches!(expr.kind, ExprKind::Closure { .. }))
        {
            self.spock_depth += 1;
            self.spock_spans.insert((expr.span.start, expr.span.end));
            return;
        }
        if !args.is_empty() || name == "getClass" {
            return;
        }
        if self
            .ignored_names
            .iter()
            .any(|pattern| wildcard_matches(pattern, name))
        {
            return;
        }
        let is_getter =
            name.starts_with("get") && name.len() > 3 && name.as_bytes()[3].is_ascii_uppercase();
        let is_is_getter = self.check_is_methods
            && name.starts_with("is")
            && name.len() > 2
            && name.as_bytes()[2].is_ascii_uppercase();
        if is_getter || is_is_getter {
            let property = if is_getter {
                format!(
                    "{}{}",
                    name.as_bytes()[3].to_ascii_lowercase() as char,
                    &name[4..]
                )
            } else {
                format!(
                    "{}{}",
                    name.as_bytes()[2].to_ascii_lowercase() as char,
                    &name[3..]
                )
            };
            if self
                .classes
                .last()
                .is_some_and(|fields| fields.contains(&property))
            {
                return;
            }
            sink.report(
                expr.span,
                format!("{name}() can probably be rewritten as {property}"),
            );
        }
    }
}

fn wildcard_matches(pattern: &str, name: &str) -> bool {
    fn matches(pattern: &[u8], name: &[u8]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some((b'*', rest)) => {
                matches(rest, name) || (!name.is_empty() && matches(pattern, &name[1..]))
            }
            Some((b'?', rest)) => !name.is_empty() && matches(rest, &name[1..]),
            Some((character, rest)) => name.first() == Some(character) && matches(rest, &name[1..]),
        }
    }
    matches(pattern.as_bytes(), name.as_bytes())
}

/// Flags an explicit return as the last statement of a method or closure.
pub struct UnnecessaryReturnKeywordRule;

impl Rule for UnnecessaryReturnKeywordRule {}

impl AstRule for UnnecessaryReturnKeywordRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method).union(NodeMask::of(NodeKind::Expr))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let block = match node {
            NodeRef::Method(method) => method.body.as_ref(),
            NodeRef::Expr(expr) => match &expr.kind {
                ExprKind::Closure { body, .. } => Some(body),
                _ => None,
            },
            _ => None,
        };
        let Some(block) = block else {
            return;
        };
        let Some(Stmt::Return(ret)) = block.statements.last() else {
            return;
        };
        if ret
            .value
            .as_ref()
            .is_some_and(|value| !matches!(value.kind, ExprKind::Closure { .. }))
        {
            sink.report(
                ret.span,
                "The return keyword is not needed and can be removed",
            );
        }
    }
}

/// Flags explicit setter calls that could use property assignment.
pub struct UnnecessarySetterRule;

impl Rule for UnnecessarySetterRule {}

impl FileRule for UnnecessarySetterRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let mut visitor = SetterVisitor {
            classes: Vec::new(),
            closure_depth: 0,
            sink,
        };
        crate::traverse::walk_script(context.script, &mut visitor);
    }
}

/// Walks the file looking for `x.setFoo(v)` calls that stand alone as statements.
struct SetterVisitor<'a, 'b> {
    classes: Vec<ClassMembers>,
    closure_depth: usize,
    sink: &'a mut DiagnosticSink<'b>,
}

#[derive(Default)]
struct ClassMembers {
    fields: std::collections::BTreeSet<String>,
    static_methods: std::collections::BTreeSet<String>,
}

impl crate::traverse::AstVisitor for SetterVisitor<'_, '_> {
    fn enter(&mut self, node: NodeRef<'_>) {
        match node {
            NodeRef::Class(class) => {
                let mut members = ClassMembers::default();
                for member in &class.members {
                    match member {
                        Item::Field(field) => {
                            members.fields.insert(field.name.clone());
                        }
                        Item::Method(method) if method.is_static => {
                            members.static_methods.insert(method.name.clone());
                        }
                        _ => {}
                    }
                }
                self.classes.push(members);
            }
            NodeRef::Stmt(Stmt::Expr(expr)) if self.closure_depth == 0 => {
                self.check_call(expr);
            }
            NodeRef::Expr(expr) if matches!(expr.kind, ExprKind::Closure { .. }) => {
                self.closure_depth += 1;
            }
            _ => {}
        }
    }

    fn exit(&mut self, node: NodeRef<'_>) {
        if matches!(node, NodeRef::Class(_)) {
            self.classes.pop();
        } else if let NodeRef::Expr(expr) = node
            && matches!(expr.kind, ExprKind::Closure { .. })
        {
            self.closure_depth = self.closure_depth.saturating_sub(1);
        }
    }
}

impl SetterVisitor<'_, '_> {
    fn check_call(&mut self, expr: &Expr) {
        // Only a call that stands alone is rewritten that easily; a call whose value
        // is used (`def c = x.setCount(2)`) is not a statement.
        let ExprKind::Call {
            receiver,
            name,
            args,
            ..
        } = &expr.kind
        else {
            return;
        };
        if args.len() != 1 {
            return;
        }
        if receiver.as_ref().is_some_and(|receiver| {
            matches!(unparen(receiver).kind, ExprKind::Super)
                || variable_name(receiver) == Some("super")
        }) {
            return;
        }
        if !name.starts_with("set") || name.len() <= 3 {
            return;
        }
        let first = name.as_bytes()[3] as char;
        if !first.is_uppercase() {
            return;
        }
        let rest = &name[4..];
        if !rest.is_empty()
            && rest
                .chars()
                .all(|character| character.is_uppercase() || character == '_')
        {
            // `setURL`, `setURLs` are setters for acronym properties.
            return;
        }
        let property = format!("{}{rest}", first.to_lowercase());
        if let Some(members) = self.classes.last() {
            if members.fields.contains(&property) {
                return;
            }
            if members.static_methods.contains(name.as_str()) {
                return;
            }
        }
        self.sink.report(
            expr.span,
            format!("{name}(...) can probably be rewritten as {property} = ..."),
        );
    }
}

/// Flags calls to `toString()` on values already known to be strings.
pub struct UnnecessaryToStringRule {
    check_assignments: bool,
}

impl Default for UnnecessaryToStringRule {
    fn default() -> Self {
        Self {
            check_assignments: true,
        }
    }
}

impl Rule for UnnecessaryToStringRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("checkAssignments") {
            self.check_assignments = value != "false";
        }
        Ok(())
    }
}

impl AstRule for UnnecessaryToStringRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
            .union(NodeMask::of(NodeKind::Field))
            .union(NodeMask::of(NodeKind::VarDecl))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Expr(expr) => check_to_string_expression(expr, sink),
            NodeRef::Field(field) => {
                if !self.check_assignments || !is_string_type(field.type_name.as_deref()) {
                    return;
                }
                let Some(init) = &field.init else {
                    return;
                };
                if is_to_string_call(init) {
                    sink.report(
                        field.span,
                        format!(
                            "Calling toString() when assigning to String field \"{}\" is unnecessary",
                            field.name
                        ),
                    );
                }
            }
            NodeRef::Stmt(Stmt::VarDecl(decl)) => {
                if !self.check_assignments || !is_string_type(decl.type_name.as_deref()) {
                    return;
                }
                let Some(init) = &decl.init else {
                    return;
                };
                if is_to_string_call(init) {
                    sink.report(
                        decl.span,
                        format!(
                            "Calling toString() when assigning to String variable \"{}\" is unnecessary",
                            decl.name
                        ),
                    );
                }
            }
            _ => {}
        }
    }
}

fn check_to_string_expression(expr: &Expr, sink: &mut DiagnosticSink<'_>) {
    match &expr.kind {
        // `"literal".toString()`, and `x + y.toString()` when the left side is a
        // String: the concatenation already produces a String.
        ExprKind::Call {
            receiver: Some(receiver),
            name,
            args,
            ..
        } if name == "toString" && args.is_empty() => {
            let receiver = unparen(receiver);
            let is_string = match &receiver.kind {
                ExprKind::Literal(Literal::String(raw)) => !raw.contains('$'),
                ExprKind::Cast { type_name, .. } => is_string_type(Some(type_name)),
                _ => false,
            };
            if is_string {
                sink.report(
                    expr.span,
                    "Calling toString() on a String expression is unnecessary",
                );
            }
        }
        ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            right,
        } => {
            let left = unparen(left);
            let is_string = matches!(&left.kind, ExprKind::Literal(Literal::String(_)));
            if is_string && is_to_string_call(unparen(right)) {
                sink.report(
                    unparen(right).span,
                    "Calling toString() on the right side of a String concatenation is unnecessary",
                );
            }
        }
        _ => {}
    }
}

/// Whether the expression is a no-argument `toString()` call.
fn is_to_string_call(expr: &Expr) -> bool {
    matches!(
        &unparen(expr).kind,
        ExprKind::Call { name, args, .. } if name == "toString" && args.is_empty()
    )
}

/// Whether a declared type is `String`.
fn is_string_type(name: Option<&str>) -> bool {
    name.is_some_and(|name| name == "String" || name == "java.lang.String")
}

/// Descriptors for the rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "AddEmptyString",
                "org.codenarc.rule.unnecessary.AddEmptyStringRule",
                Category::Unnecessary,
                Severity::Info,
                "Adding an empty string to convert a value is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(AddEmptyStringRule)),
        ),
        descriptor(
            RuleMeta::new(
                "ConsecutiveLiteralAppends",
                "org.codenarc.rule.unnecessary.ConsecutiveLiteralAppendsRule",
                Category::Unnecessary,
                Severity::Info,
                "Consecutive literal append calls should be combined.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ConsecutiveLiteralAppendsRule)),
        ),
        descriptor(
            RuleMeta::new(
                "ConsecutiveStringConcatenation",
                "org.codenarc.rule.unnecessary.ConsecutiveStringConcatenationRule",
                Category::Unnecessary,
                Severity::Info,
                "Adjacent string literals should be combined.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ConsecutiveStringConcatenationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryBigDecimalInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryBigDecimalInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "BigDecimal objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryBigDecimalInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryBigIntegerInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryBigIntegerInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "BigInteger objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryBigIntegerInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryBooleanExpression",
                "org.codenarc.rule.unnecessary.UnnecessaryBooleanExpressionRule",
                Category::Unnecessary,
                Severity::Info,
                "Boolean expressions with constants are unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryBooleanExpressionRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryBooleanInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryBooleanInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Boolean objects should not be constructed directly.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryBooleanInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCallForLastElement",
                "org.codenarc.rule.unnecessary.UnnecessaryCallForLastElementRule",
                Category::Unnecessary,
                Severity::Info,
                "The last element has a simpler accessor.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCallForLastElementRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCallToSubstring",
                "org.codenarc.rule.unnecessary.UnnecessaryCallToSubstringRule",
                Category::Unnecessary,
                Severity::Info,
                "substring(0) returns the original string.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCallToSubstringRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCatchBlock",
                "org.codenarc.rule.unnecessary.UnnecessaryCatchBlockRule",
                Category::Unnecessary,
                Severity::Info,
                "Catch blocks that rethrow the exception are unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCatchBlockRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCollectionCall",
                "org.codenarc.rule.unnecessary.UnnecessaryCollectionCallRule",
                Category::Unnecessary,
                Severity::Info,
                "Calls such as containsAll on the collection itself are useless.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCollectionCallRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryConstructor",
                "org.codenarc.rule.unnecessary.UnnecessaryConstructorRule",
                Category::Unnecessary,
                Severity::Info,
                "An empty public no-argument constructor is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryConstructorRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryDefInFieldDeclaration",
                "org.codenarc.rule.unnecessary.UnnecessaryDefInFieldDeclarationRule",
                Category::Unnecessary,
                Severity::Info,
                "`def` is unneeded when a field has a type or modifier.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryDefInFieldDeclarationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryDefInMethodDeclaration",
                "org.codenarc.rule.unnecessary.UnnecessaryDefInMethodDeclarationRule",
                Category::Unnecessary,
                Severity::Info,
                "`def` is unneeded when a method has a modifier.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryDefInMethodDeclarationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryDefInVariableDeclaration",
                "org.codenarc.rule.unnecessary.UnnecessaryDefInVariableDeclarationRule",
                Category::Unnecessary,
                Severity::Info,
                "`def` is unneeded when a variable has a type or modifier.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryDefInVariableDeclarationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryDotClass",
                "org.codenarc.rule.unnecessary.UnnecessaryDotClassRule",
                Category::Unnecessary,
                Severity::Info,
                "`X.class` can be shortened to `X`.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryDotClassRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryDoubleInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryDoubleInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Double objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryDoubleInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryElseStatement",
                "org.codenarc.rule.unnecessary.UnnecessaryElseStatementRule",
                Category::Unnecessary,
                Severity::Info,
                "The else branch is unnecessary after returning branches.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryElseStatementRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryFinalOnPrivateMethod",
                "org.codenarc.rule.unnecessary.UnnecessaryFinalOnPrivateMethodRule",
                Category::Unnecessary,
                Severity::Info,
                "Private methods cannot be overridden, so `final` is unneeded.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryFinalOnPrivateMethodRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryFloatInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryFloatInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Float objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryFloatInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryIfStatement",
                "org.codenarc.rule.unnecessary.UnnecessaryIfStatementRule",
                Category::Unnecessary,
                Severity::Info,
                "If statements that return true/false are unnecessary.",
            ),
            || RuleInstanceImpl::File(Box::new(UnnecessaryIfStatementRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryInstanceOfCheck",
                "org.codenarc.rule.unnecessary.UnnecessaryInstanceOfCheckRule",
                Category::Unnecessary,
                Severity::Info,
                "An instanceof check on a boolean expression can never be true.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryInstanceOfCheckRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryInstantiationToGetClass",
                "org.codenarc.rule.unnecessary.UnnecessaryInstantiationToGetClassRule",
                Category::Unnecessary,
                Severity::Info,
                "Use `X.class` instead of instantiating an object to call getClass().",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryInstantiationToGetClassRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryIntegerInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryIntegerInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Integer objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryIntegerInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryLongInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryLongInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Long objects should be written as literals.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryLongInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryModOne",
                "org.codenarc.rule.unnecessary.UnnecessaryModOneRule",
                Category::Unnecessary,
                Severity::Info,
                "Any expression mod 1 is zero.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryModOneRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryNullCheck",
                "org.codenarc.rule.unnecessary.UnnecessaryNullCheckRule",
                Category::Unnecessary,
                Severity::Info,
                "The safe navigation operator can replace an explicit null check.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryNullCheckRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryNullCheckBeforeInstanceOf",
                "org.codenarc.rule.unnecessary.UnnecessaryNullCheckBeforeInstanceOfRule",
                Category::Unnecessary,
                Severity::Info,
                "instanceof already returns false for null.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryNullCheckBeforeInstanceOfRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryObjectReferences",
                "org.codenarc.rule.unnecessary.UnnecessaryObjectReferencesRule",
                Category::Unnecessary,
                Severity::Info,
                "Repeated object references can use a with() block.",
            ),
            || RuleInstanceImpl::File(Box::new(UnnecessaryObjectReferencesRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryOverridingMethod",
                "org.codenarc.rule.unnecessary.UnnecessaryOverridingMethodRule",
                Category::Unnecessary,
                Severity::Info,
                "The overriding method only calls the superclass method.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryOverridingMethodRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryPackageReference",
                "org.codenarc.rule.unnecessary.UnnecessaryPackageReferenceRule",
                Category::Unnecessary,
                Severity::Info,
                "Default imports do not need their package prefix.",
            ),
            || RuleInstanceImpl::File(Box::new(UnnecessaryPackageReferenceRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryParenthesesForMethodCallWithClosure",
                "org.codenarc.rule.unnecessary.UnnecessaryParenthesesForMethodCallWithClosureRule",
                Category::Unnecessary,
                Severity::Info,
                "Parentheses around a trailing closure are unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryParenthesesForMethodCallWithClosureRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryPublicModifier",
                "org.codenarc.rule.unnecessary.UnnecessaryPublicModifierRule",
                Category::Unnecessary,
                Severity::Info,
                "The `public` modifier is not needed.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryPublicModifierRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessarySafeNavigationOperator",
                "org.codenarc.rule.unnecessary.UnnecessarySafeNavigationOperatorRule",
                Category::Unnecessary,
                Severity::Info,
                "Safe navigation on a constant is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessarySafeNavigationOperatorRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessarySelfAssignment",
                "org.codenarc.rule.unnecessary.UnnecessarySelfAssignmentRule",
                Category::Unnecessary,
                Severity::Info,
                "Self-assignment is pointless.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessarySelfAssignmentRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryStringInstantiation",
                "org.codenarc.rule.unnecessary.UnnecessaryStringInstantiationRule",
                Category::Unnecessary,
                Severity::Info,
                "Use a string literal instead of the String constructor.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryStringInstantiationRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryTernaryExpression",
                "org.codenarc.rule.unnecessary.UnnecessaryTernaryExpressionRule",
                Category::Unnecessary,
                Severity::Info,
                "The ternary expression is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryTernaryExpressionRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryTransientModifier",
                "org.codenarc.rule.unnecessary.UnnecessaryTransientModifierRule",
                Category::Unnecessary,
                Severity::Info,
                "`transient` has no effect outside serializable classes.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryTransientModifierRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCast",
                "org.codenarc.rule.unnecessary.UnnecessaryCastRule",
                Category::Unnecessary,
                Severity::Warning,
                "The cast is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCastRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryCollectCall",
                "org.codenarc.rule.unnecessary.UnnecessaryCollectCallRule",
                Category::Unnecessary,
                Severity::Info,
                "collect() can use a spread expression.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryCollectCallRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryGString",
                "org.codenarc.rule.unnecessary.UnnecessaryGStringRule",
                Category::Unnecessary,
                Severity::Info,
                "Double-quoted strings without interpolation can use single quotes.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryGStringRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryGetter",
                "org.codenarc.rule.unnecessary.UnnecessaryGetterRule",
                Category::Unnecessary,
                Severity::Info,
                "Getter calls can use property access.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryGetterRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryReturnKeyword",
                "org.codenarc.rule.unnecessary.UnnecessaryReturnKeywordRule",
                Category::Unnecessary,
                Severity::Info,
                "The return keyword is optional at the end of a method or closure.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryReturnKeywordRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessarySetter",
                "org.codenarc.rule.unnecessary.UnnecessarySetterRule",
                Category::Unnecessary,
                Severity::Info,
                "Setter calls can use property assignment.",
            ),
            || RuleInstanceImpl::File(Box::new(UnnecessarySetterRule)),
        ),
        descriptor(
            RuleMeta::new(
                "UnnecessaryToString",
                "org.codenarc.rule.unnecessary.UnnecessaryToStringRule",
                Category::Unnecessary,
                Severity::Warning,
                "toString() on a String is unnecessary.",
            ),
            || RuleInstanceImpl::Ast(Box::new(UnnecessaryToStringRule::default())),
        ),
    ]
}
