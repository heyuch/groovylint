//! `CodeNarc` formatting rules.
//!
//! Most of these only look at source lines and brace positions, so they are
//! implemented on the raw text rather than the AST.

use groovylint_core::Severity;
use groovylint_semantics::{ContainerIndex, FactPlan};
use groovylint_syntax::ast::{Block, ClassDecl, ClassKind, Expr, ExprKind, Item, MethodDecl, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use groovylint_syntax::token::TokenKind;

use crate::rule::{
    AstRule, Category, DiagnosticSink, FileContext, FileRule, NodeKind, NodeMask, NodeRef, Rule,
    RuleMeta, TokenRule,
};

fn line_of(context: &FileContext<'_>, offset: usize) -> usize {
    context.source.line_col(offset).line
}

fn line_is_blank(context: &FileContext<'_>, line: usize) -> bool {
    context
        .source
        .line_text(line)
        .is_some_and(|text| text.trim().is_empty())
}

fn report_line(
    context: &FileContext<'_>,
    sink: &mut DiagnosticSink<'_>,
    line: usize,
    message: &str,
) {
    let Some(span) = context.source.line_span(line) else {
        return;
    };
    sink.report(span, message.to_string());
}

/// Returns whether a class declaration fits on one line.
fn is_single_line_class(context: &FileContext<'_>, class: &ClassDecl) -> bool {
    line_of(context, class.span.start) == line_of(context, class.span.end)
}

/// Returns the line holding the opening brace of a class body.
fn class_brace_line(context: &FileContext<'_>, class: &ClassDecl) -> Option<usize> {
    let start = line_of(context, class.span.start);
    let end = line_of(context, class.span.end);
    for line in start..=end {
        if context.source.line_text(line)?.contains('{') {
            return Some(line);
        }
    }
    None
}

fn is_blank(context: &FileContext<'_>, line: usize) -> bool {
    context
        .source
        .line_text(line)
        .is_some_and(|text| text.trim().is_empty())
}

fn trimmed(context: &FileContext<'_>, line: usize) -> String {
    context
        .source
        .line_text(line)
        .map_or_default(|text| text.trim().to_string())
}

/// Requires a blank line before the closing brace of every class.
#[derive(Default)]
pub struct ClassEndsWithBlankLineRule {
    blank_line_required: Option<bool>,
    ignore_single_line_classes: Option<bool>,
    ignore_inner_classes: bool,
    depth: usize,
}

impl Rule for ClassEndsWithBlankLineRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("blankLineRequired") {
            self.blank_line_required = Some(value != "false");
        }
        if let Some(value) = properties.get("ignoreSingleLineClasses") {
            self.ignore_single_line_classes = Some(value != "false");
        }
        if let Some(value) = properties.get("ignoreInnerClasses") {
            self.ignore_inner_classes = value != "false";
        }
        Ok(())
    }
}

impl AstRule for ClassEndsWithBlankLineRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class).union(NodeMask::of(NodeKind::Expr))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node {
            if let ExprKind::New {
                body: Some(items), ..
            } = &expr.kind
            {
                self.check_anonymous_end(context, sink, expr, items);
            }
            return;
        }
        let NodeRef::Class(class) = node else {
            return;
        };
        let inner = self.depth > 0;
        self.depth += 1;

        let required = self.blank_line_required.unwrap_or(true);
        let ignore_single = self.ignore_single_line_classes.unwrap_or(true);
        if inner && self.ignore_inner_classes {
            return;
        }
        let single_line = is_single_line_class(context, class);
        if single_line && (ignore_single || !required) {
            return;
        }
        let last = line_of(context, class.span.end);
        if single_line {
            report_line(context, sink, last, "Single line classes are not allowed");
            return;
        }
        let closes_with_brace = trimmed(context, last) == "}";
        let blank_before = is_blank(context, last.saturating_sub(1));
        if required && (!closes_with_brace || !blank_before) {
            report_line(
                context,
                sink,
                last,
                "Class does not end with a blank line before the closing brace",
            );
        }
        if !required && closes_with_brace && blank_before {
            report_line(
                context,
                sink,
                last,
                "Class ends with an empty line before the closing brace",
            );
        }
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.depth = self.depth.saturating_sub(1);
        }
    }
}

/// Requires a blank line after the opening brace of every class.
#[derive(Default)]
pub struct ClassStartsWithBlankLineRule {
    blank_line_required: Option<bool>,
    ignore_single_line_classes: Option<bool>,
    ignore_inner_classes: bool,
    depth: usize,
}

impl Rule for ClassStartsWithBlankLineRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("blankLineRequired") {
            self.blank_line_required = Some(value != "false");
        }
        if let Some(value) = properties.get("ignoreSingleLineClasses") {
            self.ignore_single_line_classes = Some(value != "false");
        }
        if let Some(value) = properties.get("ignoreInnerClasses") {
            self.ignore_inner_classes = value != "false";
        }
        Ok(())
    }
}

impl AstRule for ClassStartsWithBlankLineRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Class).union(NodeMask::of(NodeKind::Expr))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node {
            if let ExprKind::New {
                body: Some(items), ..
            } = &expr.kind
            {
                self.check_anonymous_start(context, sink, expr, items);
            }
            return;
        }
        let NodeRef::Class(class) = node else {
            return;
        };
        let inner = self.depth > 0;
        self.depth += 1;

        let required = self.blank_line_required.unwrap_or(true);
        let ignore_single = self.ignore_single_line_classes.unwrap_or(true);
        if inner && self.ignore_inner_classes {
            return;
        }
        let single_line = is_single_line_class(context, class);
        if single_line && (ignore_single || !required) {
            return;
        }
        if single_line {
            report_line(
                context,
                sink,
                line_of(context, class.span.start),
                "Single line classes are not allowed",
            );
            return;
        }

        if class.members.is_empty() && matches!(class.kind, ClassKind::Class) {
            return;
        }
        let start = line_of(context, class.span.start);
        if !required {
            let member_on_start = class.members.iter().any(|member| {
                member_span(member).is_some_and(|span| line_of(context, span.start) == start)
            });
            if member_on_start {
                return;
            }
            if is_blank(context, start + 1) {
                report_line(
                    context,
                    sink,
                    start + 1,
                    "Class starts with a blank line after the opening brace",
                );
            }
            return;
        }

        let Some(brace) = class_brace_line(context, class) else {
            return;
        };
        let after_brace = brace + 1;
        if trimmed(context, after_brace).is_empty() {
            if after_brace >= line_of(context, class.span.end) {
                return;
            }
            for member in &class.members {
                let Some(span) = member_span(member) else {
                    continue;
                };
                let line = line_of(context, span.start);
                if line == start || line == start + 1 {
                    report_line(
                        context,
                        sink,
                        line,
                        "Class does not start with a blank line after the opening brace",
                    );
                }
            }
            return;
        }
        report_line(
            context,
            sink,
            start + 1,
            "Class does not start with a blank line after the opening brace",
        );
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.depth = self.depth.saturating_sub(1);
        }
    }
}

/// The span of a class member, for the blank-line rules.
fn member_span(member: &Item) -> Option<groovylint_core::Span> {
    use groovylint_syntax::ast::Item;
    match member {
        Item::Field(field) => Some(field.span),
        Item::Method(method) => Some(method.span),
        Item::Class(class) => Some(class.span),
        Item::Initializer(initializer) => Some(initializer.span),
        _ => None,
    }
}

fn anonymous_braces(
    context: &FileContext<'_>,
    expr: &Expr,
    items: &[Item],
) -> Option<(usize, usize)> {
    let first = items.first()?;
    let last = items.last()?;
    let source = context.source.text();
    let open = source
        .get(expr.span.start..first_span(first)?.start)?
        .rfind('{')?;
    let close = source.get(last_span(last)?.end..expr.span.end)?.find('}')?;
    Some((
        line_of(context, expr.span.start + open),
        line_of(context, last_span(last)?.end + close),
    ))
}

fn first_span(item: &Item) -> Option<groovylint_core::Span> {
    match item {
        Item::Class(class) => Some(class.span),
        Item::Method(method) => Some(method.span),
        Item::Field(field) => Some(field.span),
        Item::Initializer(initializer) => Some(initializer.span),
        Item::Statement(statement) => Some(statement.span()),
        Item::Group(items) => items.first().and_then(first_span),
    }
}

fn last_span(item: &Item) -> Option<groovylint_core::Span> {
    match item {
        Item::Class(class) => Some(class.span),
        Item::Method(method) => Some(method.span),
        Item::Field(field) => Some(field.span),
        Item::Initializer(initializer) => Some(initializer.span),
        Item::Statement(statement) => Some(statement.span()),
        Item::Group(items) => items.last().and_then(last_span),
    }
}

impl ClassEndsWithBlankLineRule {
    fn check_anonymous_end(
        &self,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
        expr: &Expr,
        items: &[Item],
    ) {
        if self.depth > 0 && self.ignore_inner_classes {
            return;
        }
        let Some((open, close)) = anonymous_braces(context, expr, items) else {
            return;
        };
        if close <= open {
            return;
        }
        let required = self.blank_line_required.unwrap_or(true);
        let blank = is_blank(context, close.saturating_sub(1));
        if required && !blank {
            report_line(
                context,
                sink,
                close,
                "Class does not end with a blank line before the closing brace",
            );
        } else if !required && blank {
            report_line(
                context,
                sink,
                close,
                "Class ends with an empty line before the closing brace",
            );
        }
    }
}

impl ClassStartsWithBlankLineRule {
    fn check_anonymous_start(
        &self,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
        expr: &Expr,
        items: &[Item],
    ) {
        if self.depth > 0 && self.ignore_inner_classes {
            return;
        }
        let Some((open, close)) = anonymous_braces(context, expr, items) else {
            return;
        };
        if close <= open {
            return;
        }
        let required = self.blank_line_required.unwrap_or(true);
        let blank = is_blank(context, open + 1);
        if required && !blank {
            report_line(
                context,
                sink,
                open + 1,
                "Class does not start with a blank line after the opening brace",
            );
        } else if !required && blank {
            report_line(
                context,
                sink,
                open + 1,
                "Class starts with a blank line after the opening brace",
            );
        }
    }
}

/// Flags a blank line directly after an opening block brace.
pub struct BlockStartsWithBlankLineRule;

impl Rule for BlockStartsWithBlankLineRule {}

impl AstRule for BlockStartsWithBlankLineRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Block(block) = node else {
            return;
        };
        let first = line_of(context, block.span.start);
        let last = line_of(context, block.span.end);
        if last <= first {
            return;
        }
        if context
            .source
            .text()
            .get(block.span.start + 1..)
            .and_then(|rest| rest.split_once('\n').map(|(line, _)| line))
            .is_some_and(|line| {
                let line = line.trim();
                !line.is_empty() && !line.ends_with("->")
            })
        {
            return;
        }
        let after = first + 1;
        if after >= last {
            return;
        }
        if is_blank(context, after) {
            report_line(
                context,
                sink,
                after,
                "Block starts with a blank line after the opening brace",
            );
        }
    }
}

/// Flags a blank line directly before a closing block brace.
pub struct BlockEndsWithBlankLineRule;

impl Rule for BlockEndsWithBlankLineRule {}

impl AstRule for BlockEndsWithBlankLineRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Block(block) = node else {
            return;
        };
        let first = line_of(context, block.span.start);
        let last = line_of(context, block.span.end);
        if last <= first {
            return;
        }
        if !trimmed(context, last).starts_with('}') {
            return;
        }
        if is_blank(context, last - 1) {
            report_line(
                context,
                sink,
                last - 1,
                "Block ends with a blank line before the closing brace",
            );
        }
    }
}

/// Requires a blank line before annotated fields.
#[derive(Default)]
pub struct MissingBlankLineBeforeAnnotatedFieldRule {
    class_lines: Vec<usize>,
}

impl Rule for MissingBlankLineBeforeAnnotatedFieldRule {}

impl AstRule for MissingBlankLineBeforeAnnotatedFieldRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Field).union(NodeMask::of(NodeKind::Class))
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.class_lines.pop();
        }
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Class(class) = node {
            let start = line_of(context, class.span.start);
            self.class_lines.push(start);
            return;
        }
        let NodeRef::Field(field) = node else {
            return;
        };
        if field.annotations.is_empty() {
            return;
        }
        let line = line_of(context, field.span.start);
        if line <= 1 {
            return;
        }
        let mut first = line;
        let mut comment_seen = false;
        while first > 1 {
            let previous = trimmed(context, first - 1);
            if previous.starts_with('@') {
                first -= 1;
            } else if previous.starts_with("//")
                || previous.starts_with("/*")
                || previous.starts_with('*')
                || previous.ends_with("*/")
            {
                comment_seen = true;
                first -= 1;
            } else {
                break;
            }
        }
        // A comment between fields is the separator CodeNarc expects.
        if comment_seen {
            return;
        }
        // An annotation written on the declaration line is already part of the
        // declaration CodeNarc sees; only a leading annotation line needs the
        // blank-line check.
        if first == line && trimmed(context, line).contains('@') {
            return;
        }
        if self
            .class_lines
            .last()
            .is_some_and(|class_line| *class_line + 1 == first)
        {
            return;
        }
        let previous = trimmed(context, first - 1);
        // `CodeNarc` deliberately skips a field that sits directly below the
        // class declaration.
        if previous.is_empty()
            || previous.starts_with("//")
            || previous.starts_with("/*")
            || previous.starts_with('*')
        {
            return;
        }
        if previous.ends_with('{') {
            return;
        }
        report_line(
            context,
            sink,
            line,
            &format!(
                "There is no blank line before the declaration for field \"{}\" that has annotations",
                field.name
            ),
        );
    }
}

/// Flags files that do not end with a newline.
pub struct FileEndsWithoutNewlineRule;

impl Rule for FileEndsWithoutNewlineRule {}

impl FileRule for FileEndsWithoutNewlineRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let text = context.source.text();
        if text.is_empty()
            || text.ends_with('\n')
            || text.trim_end_matches([' ', '\t']).ends_with('\n')
        {
            return;
        }
        let last = context.source.line_count().saturating_sub(1).max(1);
        report_line(context, sink, last, "File does not end with a newline");
    }
}

/// Flags consecutive blank lines.
pub struct ConsecutiveBlankLinesRule;

impl Rule for ConsecutiveBlankLinesRule {}

impl FileRule for ConsecutiveBlankLinesRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let count = context.source.line_count();
        for line in 2..=count {
            if line_is_blank(context, line) && line_is_blank(context, line - 1) {
                report_line(context, sink, line - 1, "File has consecutive blank lines");
            }
        }
    }
}

/// Flags blank lines before the package declaration.
pub struct BlankLineBeforePackageRule;

impl Rule for BlankLineBeforePackageRule {}

impl AstRule for BlankLineBeforePackageRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Script)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Script(script) = node else {
            return;
        };
        let Some(package) = &script.package else {
            return;
        };
        let package_line = line_of(context, package.span.start);
        if package_line <= 1 {
            return;
        }
        let mut in_block_comment = false;
        for line in 1..package_line {
            let text = trimmed(context, line);
            if in_block_comment {
                if text.contains("*/") {
                    in_block_comment = false;
                }
                continue;
            }
            if text.starts_with("/*") {
                if !text.contains("*/") {
                    in_block_comment = true;
                }
                continue;
            }
            if text.starts_with("//") {
                continue;
            }
            if text.is_empty() {
                report_line(
                    context,
                    sink,
                    1,
                    "Blank line precedes the package declaration",
                );
                return;
            }
        }
    }
}

/// Requires a blank line after the package declaration.
pub struct MissingBlankLineAfterPackageRule;

impl Rule for MissingBlankLineAfterPackageRule {}

impl AstRule for MissingBlankLineAfterPackageRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Script)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Script(script) = node else {
            return;
        };
        let Some(package) = &script.package else {
            return;
        };
        let package_line = line_of(context, package.span.start);
        let next = package_line + 1;
        if next > context.source.line_count() {
            return;
        }
        if !is_blank(context, next) {
            report_line(
                context,
                sink,
                package_line,
                "The package declaration is not followed by a blank line",
            );
        }
    }
}

/// Requires a blank line after the import block.
pub struct MissingBlankLineAfterImportsRule;

impl Rule for MissingBlankLineAfterImportsRule {}

impl AstRule for MissingBlankLineAfterImportsRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Script)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Script(script) = node else {
            return;
        };
        let placeholder = (1..=context.source.line_count()).find(|line| {
            context
                .source
                .line_text(*line)
                .is_some_and(|text| text.contains("$lastImport"))
        });
        let Some(last) = script.imports.last() else {
            if let Some(placeholder) = placeholder {
                let next = placeholder + 1;
                if next <= context.source.line_count() && !is_blank(context, next) {
                    report_line(
                        context,
                        sink,
                        next,
                        "The imports are not followed by a blank line",
                    );
                }
            }
            return;
        };
        let line = placeholder.unwrap_or_else(|| line_of(context, last.span.start)) + 1;
        if line > context.source.line_count() {
            return;
        }
        if !is_blank(context, line) {
            report_line(
                context,
                sink,
                line,
                "The imports are not followed by a blank line",
            );
        }
    }
}

/// Flags a statement on the opening line of a multi-line closure.
pub struct ClosureStatementOnOpeningLineOfMultipleLineClosureRule;

impl Rule for ClosureStatementOnOpeningLineOfMultipleLineClosureRule {}

impl AstRule for ClosureStatementOnOpeningLineOfMultipleLineClosureRule {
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
        let ExprKind::Closure { body, .. } = &expr.kind else {
            return;
        };
        let Some(first) = body.statements.first() else {
            return;
        };
        let open = line_of(context, expr.span.start);
        let close = line_of(context, expr.span.end);
        if close <= open {
            return;
        }
        if line_of(context, first.span().start) == open {
            report_line(
                context,
                sink,
                open,
                "The multi-line closure contains a statement on the opening line of the closure.",
            );
        }
    }
}

/// Flags whitespace directly after a `!` operator.
pub struct SpaceAfterNotOperatorRule;

impl Rule for SpaceAfterNotOperatorRule {}

impl FileRule for SpaceAfterNotOperatorRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let text = context.source.text();
        let bytes = text.as_bytes();
        for (index, byte) in bytes.iter().enumerate() {
            if *byte != b'!' {
                continue;
            }
            let Some(next) = bytes.get(index + 1) else {
                continue;
            };
            if *next == b'=' || *next == b'!' {
                continue;
            }
            if next.is_ascii_whitespace() {
                report_line(
                    context,
                    sink,
                    line_of(context, index),
                    "The not operator is followed by whitespace",
                );
            }
        }
    }
}

/// Requires whitespace around a closure arrow.
pub struct SpaceAroundClosureArrowRule;

impl Rule for SpaceAroundClosureArrowRule {}

impl AstRule for SpaceAroundClosureArrowRule {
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
        if !matches!(
            expr.kind,
            ExprKind::Closure {
                has_arrow: true,
                ..
            }
        ) {
            return;
        }
        let Some(text) = context.source.text().get(expr.span.range()) else {
            return;
        };
        let Some(index) = text.find("->") else {
            return;
        };
        let before = text[..index].chars().next_back();
        let after = text[index + 2..].chars().next();
        let before_ok = before.is_none_or(char::is_whitespace);
        let after_ok = after.is_none_or(|ch| ch.is_whitespace() || ch == '{');
        if before_ok && after_ok {
            return;
        }
        report_line(
            context,
            sink,
            line_of(context, expr.span.start + index),
            "The closure arrow is not surrounded by whitespace",
        );
    }
}

/// Flags whitespace between a method call name and its arguments.
#[derive(Default)]
pub struct SpaceAfterMethodCallNameRule;

impl Rule for SpaceAfterMethodCallNameRule {}

impl TokenRule for SpaceAfterMethodCallNameRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let tokens = context.tokens;
        for window in tokens.windows(2) {
            let [name, open] = window else {
                continue;
            };
            if name.kind != TokenKind::Ident || open.kind != TokenKind::LeftParen {
                continue;
            }
            let gap = &context.source.text()[name.span.end..open.span.start];
            if gap.is_empty() || gap.contains('\n') {
                continue;
            }
            if is_declaration_name(tokens, name) {
                continue;
            }
            report_line(
                context,
                sink,
                line_of(context, name.span.start),
                "There is whitespace between the method name and parenthesis in a method call",
            );
        }
    }
}

/// Whether the identifier is the name in a declaration rather than in a call.
fn is_declaration_name(
    tokens: &[groovylint_syntax::token::Token],
    name: &groovylint_syntax::token::Token,
) -> bool {
    let position = tokens
        .iter()
        .position(|token| token.span.start == name.span.start);
    let Some(position) = position else {
        return false;
    };
    let previous = position.checked_sub(1).and_then(|index| tokens.get(index));
    matches!(
        previous.map(|token| token.kind),
        Some(
            TokenKind::Def
                | TokenKind::Void
                | TokenKind::Public
                | TokenKind::Private
                | TokenKind::Protected
                | TokenKind::Static
                | TokenKind::Final
                | TokenKind::Abstract
                | TokenKind::Synchronized
        )
    )
}

/// Flags whitespace between a method declaration name and its parameter list.
pub struct SpaceAfterMethodDeclarationNameRule;

impl Rule for SpaceAfterMethodDeclarationNameRule {}

impl AstRule for SpaceAfterMethodDeclarationNameRule {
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
        let line = line_of(context, method.span.start);
        let Some(text) = context.source.line_text(line) else {
            return;
        };
        let Some(index) = text.find('(') else {
            return;
        };
        let before = &text[..index];
        if before.trim_end().len() == before.len() {
            return;
        }
        if !before.trim_end().ends_with(&method.name) {
            return;
        }
        report_line(
            context,
            sink,
            line,
            "There is trailing whitespace in the method name declaration",
        );
    }
}

/// Flags an opening brace on the wrong line.
///
/// `CodeNarc` defaults `sameLine` to true, which is what the property describes: the
/// brace belongs on the line the declaration ends on.
pub struct BracePlacementRule {
    kinds: NodeMask,
    same_line: bool,
    allow_next_line_when_multiline: bool,
}

impl BracePlacementRule {
    const fn new(kinds: NodeMask) -> Self {
        Self {
            kinds,
            same_line: true,
            allow_next_line_when_multiline: false,
        }
    }
}

impl Rule for BracePlacementRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("sameLine") {
            self.same_line = value != "false";
        }
        if let Some(value) = properties.get("allowBraceOnNextLineForMultilineDeclarations") {
            self.allow_next_line_when_multiline = value != "false";
        }
        Ok(())
    }
}

impl AstRule for BracePlacementRule {
    fn interests(&self) -> NodeMask {
        self.kinds
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(class) => self.check_class(class.span, context, sink),
            NodeRef::Method(method) => self.check_method(method, context, sink),
            NodeRef::Stmt(stmt) => self.check_statement(stmt, context, sink),
            _ => {}
        }
    }
}

impl BracePlacementRule {
    fn check_class(
        &self,
        span: groovylint_core::Span,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let start = line_of(context, span.start);
        let Some(brace) = first_line_with_brace(context, start, line_of(context, span.end)) else {
            return;
        };
        // CodeNarc only looks at whether the brace line *starts* with the brace:
        // `class A extends B {` is fine, a line holding nothing but `{` is not.
        let starts_with_brace = line_starts_with_brace(context, brace);
        if self.same_line != starts_with_brace {
            return;
        }
        let message = if self.same_line {
            "Opening brace should be on the same line as the declaration"
        } else {
            "Opening brace should be on a new line"
        };
        report_line(context, sink, brace, message);
    }

    fn check_method(
        &self,
        method: &MethodDecl,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        // Interfaces and abstract methods have no body, so they have no brace.
        let Some(body) = &method.body else {
            return;
        };
        let declaration = line_of(context, method.span.start);
        let body_start = line_of(context, body.span.start);
        let brace_on_same_line = brace_follows_header(context, body.span.start);
        if self.same_line == brace_on_same_line {
            return;
        }
        if !self.same_line {
            report_line(
                context,
                sink,
                declaration,
                "Opening brace should be on a new line",
            );
            return;
        }
        let multiline = line_of(context, method.span.end) > declaration;
        if multiline
            && self.allow_next_line_when_multiline
            && line_starts_with_brace(context, body_start)
        {
            return;
        }
        report_line(
            context,
            sink,
            declaration,
            "Opening brace should be on the same line as the declaration",
        );
    }

    fn check_statement(
        &self,
        stmt: &Stmt,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let Some(body) = statement_block(stmt) else {
            return;
        };
        let brace_on_same_line = brace_follows_header(context, body.span.start);
        if self.same_line == brace_on_same_line {
            return;
        }
        let message = if self.same_line {
            "Opening brace should be on the same line as the declaration"
        } else {
            "Opening brace should be on a new line"
        };
        report_line(context, sink, line_of(context, stmt.span().start), message);
    }
}

/// The block a statement opens, when the rule cares about its braces.
fn statement_block(stmt: &Stmt) -> Option<&Block> {
    if let Stmt::Try(statement) = stmt {
        return Some(&statement.body);
    }
    let block: &Stmt = match stmt {
        Stmt::If(statement) => &statement.then_branch,
        Stmt::While(statement) => &statement.body,
        Stmt::For(statement) => &statement.body,
        Stmt::ForEach(statement) => &statement.body,
        _ => return None,
    };
    match block {
        Stmt::Block(block) => Some(block),
        _ => None,
    }
}

/// Whether the brace that opens a body sits on the line its header ends on.
fn brace_follows_header(context: &FileContext<'_>, brace: usize) -> bool {
    let previous = last_visible_offset(context, brace.saturating_sub(1));
    line_of(context, previous) == line_of(context, brace)
}

fn last_visible_offset(context: &FileContext<'_>, before: usize) -> usize {
    let text = context.source.text();
    let mut index = before.min(text.len());
    while index > 0 {
        let character = text[..index].chars().next_back();
        match character {
            Some(character) if character.is_whitespace() => index -= character.len_utf8(),
            _ => return index.saturating_sub(1),
        }
    }
    0
}

fn first_line_with_brace(context: &FileContext<'_>, from: usize, to: usize) -> Option<usize> {
    (from..=to).find(|line| {
        context
            .source
            .line_text(*line)
            .is_some_and(|text| text.contains('{'))
    })
}

fn line_starts_with_brace(context: &FileContext<'_>, line: usize) -> bool {
    context
        .source
        .line_text(line)
        .is_some_and(|text| text.trim_start().starts_with('{'))
}

/// Flags indentation that is not a multiple of the configured width.
#[derive(Default)]
pub struct IndentationRule {
    spaces_per_indent_level: Option<usize>,
}

impl Rule for IndentationRule {
    fn facts(&self) -> Option<FactPlan> {
        Some(FactPlan::CONTAINERS)
    }

    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        self.spaces_per_indent_level = match properties.get("spacesPerIndentLevel") {
            None => None,
            Some(value) => Some(
                value
                    .parse()
                    .map_err(|_| "spacesPerIndentLevel must be a number".to_string())?,
            ),
        };
        Ok(())
    }
}

impl FileRule for IndentationRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let width = self.spaces_per_indent_level.unwrap_or(4);
        if width == 0 {
            return;
        }
        let containers = context
            .facts
            .map_or_else(ContainerIndex::default, ContainerIndex::from_facts);
        for line in 1..=context.source.line_count() {
            let Some(text) = context.source.line_text(line) else {
                continue;
            };
            let trimmed = text.trim_start();
            if trimmed.is_empty()
                || trimmed.starts_with('*')
                || trimmed.starts_with("/*")
                || trimmed.starts_with("//")
                || trimmed.starts_with('}')
            {
                continue;
            }
            let mut indent = 0;
            for ch in text.chars() {
                match ch {
                    ' ' | '\t' => indent += 1,
                    _ => break,
                }
            }
            let Some(span) = context.source.line_span(line) else {
                continue;
            };
            if containers.is_continuation(span.start + indent, span.start) {
                continue;
            }
            if indent % width != 0 {
                sink.report(
                    span,
                    format!("The indentation is not a multiple of {width} spaces"),
                );
            }
        }
    }
}

/// Flags lines longer than the configured maximum.
pub struct LineLengthRule {
    length: usize,
    ignore_imports: bool,
    ignore_packages: bool,
    ignore_line_regex: Option<regex::Regex>,
}

impl Default for LineLengthRule {
    fn default() -> Self {
        Self {
            length: 120,
            ignore_imports: true,
            ignore_packages: true,
            ignore_line_regex: None,
        }
    }
}

impl Rule for LineLengthRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("length") {
            self.length = value
                .parse()
                .map_err(|_| "length must be a number".to_string())?;
        }
        if let Some(value) = properties.get("ignoreImportStatements") {
            self.ignore_imports = value != "false";
        }
        if let Some(value) = properties.get("ignorePackageStatements") {
            self.ignore_packages = value != "false";
        }
        if let Some(value) = properties.get("ignoreLineRegex") {
            self.ignore_line_regex = Some(
                regex::Regex::new(value)
                    .map_err(|error| format!("invalid ignoreLineRegex: {error}"))?,
            );
        }
        Ok(())
    }
}

impl FileRule for LineLengthRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for line in 1..=context.source.line_count() {
            let Some(text) = context.source.line_text(line) else {
                continue;
            };
            if text.chars().count() <= self.length {
                continue;
            }
            let trimmed = text.trim_start();
            if (trimmed.starts_with("import ") && self.ignore_imports)
                || (trimmed.starts_with("package ") && self.ignore_packages)
            {
                continue;
            }
            if self
                .ignore_line_regex
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(text))
            {
                continue;
            }
            if let Some(span) = context.source.line_span(line) {
                sink.report(
                    span,
                    format!(
                        "The line exceeds {} characters. The line is {} characters.",
                        self.length,
                        text.chars().count()
                    ),
                );
            }
        }
    }
}

/// Flags map entries without spaces around the colon.
pub struct SpaceAroundMapEntryColonRule;

impl Rule for SpaceAroundMapEntryColonRule {}

impl AstRule for SpaceAroundMapEntryColonRule {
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
        let ExprKind::Map(entries) = &expr.kind else {
            return;
        };
        for (key, value) in entries {
            let start = key.span.end;
            let end = value.span.start;
            if start >= end {
                continue;
            }
            let Some(between) = context.source.text().get(start..end) else {
                continue;
            };
            let Some(colon) = between.find(':') else {
                continue;
            };
            let before = between[..colon].chars().next_back();
            let after = between[colon + 1..].chars().next();
            if before.is_some_and(|ch| !ch.is_whitespace())
                || after.is_some_and(|ch| !ch.is_whitespace())
            {
                sink.report(expr.span, "Map entry colon should be surrounded by spaces");
            }
        }
    }
}

/// Descriptors for the formatting rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "LineLength",
                "org.codenarc.rule.formatting.LineLengthRule",
                Category::Formatting,
                Severity::Warning,
                "Lines should not exceed the configured length.",
            ),
            || RuleInstanceImpl::File(Box::new(LineLengthRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAroundMapEntryColon",
                "org.codenarc.rule.formatting.SpaceAroundMapEntryColonRule",
                Category::Formatting,
                Severity::Info,
                "Map entry colons should be surrounded by spaces.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceAroundMapEntryColonRule)),
        ),
        descriptor(
            RuleMeta::new(
                "TrailingWhitespace",
                "org.codenarc.rule.formatting.TrailingWhitespaceRule",
                Category::Formatting,
                Severity::Info,
                "Checks for lines that end with whitespace characters.",
            ),
            || RuleInstanceImpl::File(Box::new(TrailingWhitespaceRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterCatch",
                "org.codenarc.rule.formatting.SpaceAfterCatchRule",
                Category::Formatting,
                Severity::Info,
                "Keywords should be followed by exactly one space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterCatchRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterFor",
                "org.codenarc.rule.formatting.SpaceAfterForRule",
                Category::Formatting,
                Severity::Info,
                "Keywords should be followed by exactly one space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterForRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterIf",
                "org.codenarc.rule.formatting.SpaceAfterIfRule",
                Category::Formatting,
                Severity::Info,
                "Keywords should be followed by exactly one space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterIfRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterSwitch",
                "org.codenarc.rule.formatting.SpaceAfterSwitchRule",
                Category::Formatting,
                Severity::Info,
                "Keywords should be followed by exactly one space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterSwitchRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterWhile",
                "org.codenarc.rule.formatting.SpaceAfterWhileRule",
                Category::Formatting,
                Severity::Info,
                "Keywords should be followed by exactly one space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterWhileRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterComma",
                "org.codenarc.rule.formatting.SpaceAfterCommaRule",
                Category::Formatting,
                Severity::Info,
                "Commas should be followed by a space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterCommaRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterSemicolon",
                "org.codenarc.rule.formatting.SpaceAfterSemicolonRule",
                Category::Formatting,
                Severity::Info,
                "Semicolons should be followed by a space.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterSemicolonRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterNotOperator",
                "org.codenarc.rule.formatting.SpaceAfterNotOperatorRule",
                Category::Formatting,
                Severity::Info,
                "The `!` operator should not be followed by whitespace.",
            ),
            || RuleInstanceImpl::File(Box::new(SpaceAfterNotOperatorRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterOpeningBrace",
                "org.codenarc.rule.formatting.SpaceAfterOpeningBraceRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces should be followed by a space.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceAfterOpeningBraceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterClosingBrace",
                "org.codenarc.rule.formatting.SpaceAfterClosingBraceRule",
                Category::Formatting,
                Severity::Info,
                "Closing braces should be followed by a space.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceAfterClosingBraceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceBeforeClosingBrace",
                "org.codenarc.rule.formatting.SpaceBeforeClosingBraceRule",
                Category::Formatting,
                Severity::Info,
                "Closing braces should be preceded by a space.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceBeforeClosingBraceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceBeforeOpeningBrace",
                "org.codenarc.rule.formatting.SpaceBeforeOpeningBraceRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces should be preceded by a space.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceBeforeOpeningBraceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceInsideParentheses",
                "org.codenarc.rule.formatting.SpaceInsideParenthesesRule",
                Category::Formatting,
                Severity::Info,
                "Parentheses should not contain inner whitespace.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceInsideParenthesesRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAroundOperator",
                "org.codenarc.rule.formatting.SpaceAroundOperatorRule",
                Category::Formatting,
                Severity::Info,
                "Binary operators should be surrounded by whitespace.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAroundOperatorRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterMethodCallName",
                "org.codenarc.rule.formatting.SpaceAfterMethodCallNameRule",
                Category::Formatting,
                Severity::Info,
                "Method calls should not have space before arguments.",
            ),
            || RuleInstanceImpl::Token(Box::new(SpaceAfterMethodCallNameRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAfterMethodDeclarationName",
                "org.codenarc.rule.formatting.SpaceAfterMethodDeclarationNameRule",
                Category::Formatting,
                Severity::Info,
                "Method declarations should not have space before the parameter list.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceAfterMethodDeclarationNameRule)),
        ),
        descriptor(
            RuleMeta::new(
                "Indentation",
                "org.codenarc.rule.formatting.IndentationRule",
                Category::Formatting,
                Severity::Info,
                "Lines should be indented by a multiple of the configured width.",
            ),
            || RuleInstanceImpl::File(Box::new(IndentationRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "ConsecutiveBlankLines",
                "org.codenarc.rule.formatting.ConsecutiveBlankLinesRule",
                Category::Formatting,
                Severity::Info,
                "Files should not contain consecutive blank lines.",
            ),
            || RuleInstanceImpl::File(Box::new(ConsecutiveBlankLinesRule)),
        ),
        descriptor(
            RuleMeta::new(
                "FileEndsWithoutNewline",
                "org.codenarc.rule.formatting.FileEndsWithoutNewlineRule",
                Category::Formatting,
                Severity::Info,
                "Files should end with a newline.",
            ),
            || RuleInstanceImpl::File(Box::new(FileEndsWithoutNewlineRule)),
        ),
        descriptor(
            RuleMeta::new(
                "SpaceAroundClosureArrow",
                "org.codenarc.rule.formatting.SpaceAroundClosureArrowRule",
                Category::Formatting,
                Severity::Info,
                "The closure arrow should be surrounded by whitespace.",
            ),
            || RuleInstanceImpl::Ast(Box::new(SpaceAroundClosureArrowRule)),
        ),
        descriptor(
            RuleMeta::new(
                "BracesForClass",
                "org.codenarc.rule.formatting.BracesForClassRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces for classes belong on the declaration line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(BracePlacementRule::new(NodeMask::of(
                    NodeKind::Class,
                ))))
            },
        ),
        descriptor(
            RuleMeta::new(
                "BracesForMethod",
                "org.codenarc.rule.formatting.BracesForMethodRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces for methods belong on the declaration line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(BracePlacementRule::new(NodeMask::of(
                    NodeKind::Method,
                ))))
            },
        ),
        descriptor(
            RuleMeta::new(
                "BracesForForLoop",
                "org.codenarc.rule.formatting.BracesForForLoopRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces for loops belong on the statement line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(BracePlacementRule::new(
                    NodeMask::of(NodeKind::For).union(NodeMask::of(NodeKind::ForEach)),
                )))
            },
        ),
        descriptor(
            RuleMeta::new(
                "BracesForIfElse",
                "org.codenarc.rule.formatting.BracesForIfElseRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces for if statements belong on the statement line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(BracePlacementRule::new(NodeMask::of(
                    NodeKind::If,
                ))))
            },
        ),
        descriptor(
            RuleMeta::new(
                "BracesForTryCatchFinally",
                "org.codenarc.rule.formatting.BracesForTryCatchFinallyRule",
                Category::Formatting,
                Severity::Info,
                "Opening braces for try statements belong on the statement line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(BracePlacementRule::new(NodeMask::of(
                    NodeKind::Try,
                ))))
            },
        ),
        descriptor(
            RuleMeta::new(
                "BlockEndsWithBlankLine",
                "org.codenarc.rule.formatting.BlockEndsWithBlankLineRule",
                Category::Formatting,
                Severity::Info,
                "Blocks should not end with a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(BlockEndsWithBlankLineRule)),
        ),
        descriptor(
            RuleMeta::new(
                "BlockStartsWithBlankLine",
                "org.codenarc.rule.formatting.BlockStartsWithBlankLineRule",
                Category::Formatting,
                Severity::Info,
                "Blocks should not start with a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(BlockStartsWithBlankLineRule)),
        ),
        descriptor(
            RuleMeta::new(
                "ClassEndsWithBlankLine",
                "org.codenarc.rule.formatting.ClassEndsWithBlankLineRule",
                Category::Formatting,
                Severity::Info,
                "Classes should end with a blank line before the closing brace.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ClassEndsWithBlankLineRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "ClassStartsWithBlankLine",
                "org.codenarc.rule.formatting.ClassStartsWithBlankLineRule",
                Category::Formatting,
                Severity::Info,
                "Classes should start with a blank line after the opening brace.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ClassStartsWithBlankLineRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "BlankLineBeforePackage",
                "org.codenarc.rule.formatting.BlankLineBeforePackageRule",
                Category::Formatting,
                Severity::Info,
                "The package declaration should be preceded by a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(BlankLineBeforePackageRule)),
        ),
        descriptor(
            RuleMeta::new(
                "MissingBlankLineAfterImports",
                "org.codenarc.rule.formatting.MissingBlankLineAfterImportsRule",
                Category::Formatting,
                Severity::Info,
                "The import block should be followed by a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(MissingBlankLineAfterImportsRule)),
        ),
        descriptor(
            RuleMeta::new(
                "MissingBlankLineAfterPackage",
                "org.codenarc.rule.formatting.MissingBlankLineAfterPackageRule",
                Category::Formatting,
                Severity::Info,
                "The package declaration should be followed by a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(MissingBlankLineAfterPackageRule)),
        ),
        descriptor(
            RuleMeta::new(
                "MissingBlankLineBeforeAnnotatedField",
                "org.codenarc.rule.formatting.MissingBlankLineBeforeAnnotatedFieldRule",
                Category::Formatting,
                Severity::Info,
                "Annotated fields should be preceded by a blank line.",
            ),
            || RuleInstanceImpl::Ast(Box::new(MissingBlankLineBeforeAnnotatedFieldRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "ClosureStatementOnOpeningLineOfMultipleLineClosure",
                "org.codenarc.rule.formatting.ClosureStatementOnOpeningLineOfMultipleLineClosureRule",
                Category::Formatting,
                Severity::Info,
                "Multi-line closures should not start on the opening line.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(
                    ClosureStatementOnOpeningLineOfMultipleLineClosureRule,
                ))
            },
        ),
    ]
}

/// Flags lines that end in whitespace.
pub struct TrailingWhitespaceRule;

impl Rule for TrailingWhitespaceRule {}

impl FileRule for TrailingWhitespaceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for line in 1..=context.source.line_count() {
            let Some(text) = context.source.line_text(line) else {
                continue;
            };
            if !text.ends_with([' ', '\t']) {
                continue;
            }
            report_line(context, sink, line, "Line ends with whitespace characters");
        }
    }
}

/// Returns the gap between two offsets as a string slice.
fn gap(source: &str, from: usize, to: usize) -> &str {
    if to <= from {
        return "";
    }
    source.get(from..to).unwrap_or_default()
}

/// Checks that a keyword is followed by exactly one space and `(`.
fn check_keyword_spacing(
    context: &FileContext<'_>,
    sink: &mut DiagnosticSink<'_>,
    kind: TokenKind,
    keyword: &str,
) {
    let source = context.source.text();
    for (index, token) in context.tokens.iter().enumerate() {
        if token.kind != kind {
            continue;
        }
        let Some(next) = context.tokens.get(index + 1) else {
            continue;
        };
        if next.kind != TokenKind::LeftParen {
            continue;
        }
        if gap(source, token.span.end, next.span.start) == " " {
            continue;
        }
        report_line(
            context,
            sink,
            line_of(context, token.span.start),
            &format!(
                "The {keyword} keyword is not followed by exactly one space and an opening parenthesis"
            ),
        );
    }
}

macro_rules! keyword_space_rule {
    ($struct_name:ident, $rule:literal, $keyword:literal, $kind:expr, $description:literal) => {
        #[doc = $description]
        pub struct $struct_name;

        impl Rule for $struct_name {}

        impl TokenRule for $struct_name {
            fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
                check_keyword_spacing(context, sink, $kind, $keyword);
            }
        }
    };
}

keyword_space_rule!(
    SpaceAfterIfRule,
    "SpaceAfterIf",
    "if",
    TokenKind::If,
    "Requires exactly one space between `if` and `(`."
);
keyword_space_rule!(
    SpaceAfterForRule,
    "SpaceAfterFor",
    "for",
    TokenKind::For,
    "Requires exactly one space between `for` and `(`."
);
keyword_space_rule!(
    SpaceAfterWhileRule,
    "SpaceAfterWhile",
    "while",
    TokenKind::While,
    "Requires exactly one space between `while` and `(`."
);
keyword_space_rule!(
    SpaceAfterSwitchRule,
    "SpaceAfterSwitch",
    "switch",
    TokenKind::Switch,
    "Requires exactly one space between `switch` and `(`."
);
keyword_space_rule!(
    SpaceAfterCatchRule,
    "SpaceAfterCatch",
    "catch",
    TokenKind::Catch,
    "Requires exactly one space between `catch` and `(`."
);

/// Flags a comma that is not followed by whitespace.
pub struct SpaceAfterCommaRule;

impl Rule for SpaceAfterCommaRule {}

impl TokenRule for SpaceAfterCommaRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        check_space_after_token(context, sink, TokenKind::Comma, "comma");
    }
}

/// Flags a semicolon that is not followed by whitespace.
pub struct SpaceAfterSemicolonRule;

impl Rule for SpaceAfterSemicolonRule {}

impl TokenRule for SpaceAfterSemicolonRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        check_space_after_token(context, sink, TokenKind::Semicolon, "semicolon");
    }
}

fn check_space_after_token(
    context: &FileContext<'_>,
    sink: &mut DiagnosticSink<'_>,
    kind: TokenKind,
    label: &str,
) {
    let source = context.source.text();
    for (index, token) in context.tokens.iter().enumerate() {
        if token.kind != kind {
            continue;
        }
        let Some(next) = context.tokens.get(index + 1) else {
            continue;
        };
        if next.kind == TokenKind::Newline || next.kind == TokenKind::Eof {
            continue;
        }
        if !gap(source, token.span.end, next.span.start).is_empty() {
            continue;
        }
        report_line(
            context,
            sink,
            line_of(context, token.span.start),
            &format!("The {label} is not followed by a space or whitespace"),
        );
    }
}

/// Flags block braces that are not followed by whitespace.
#[derive(Default)]
pub struct SpaceAfterOpeningBraceRule {
    ignore_empty_block: bool,
    check_closure_map_entry_value: Option<bool>,
}

impl Rule for SpaceAfterOpeningBraceRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        self.ignore_empty_block = properties
            .get("ignoreEmptyBlock")
            .is_some_and(|value| value == "true");
        self.check_closure_map_entry_value = properties
            .get("checkClosureMapEntryValue")
            .map(|value| value != "false");
        Ok(())
    }
}

impl AstRule for SpaceAfterOpeningBraceRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block).union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let offset = match node {
            NodeRef::Block(block) => {
                if self.ignore_empty_block && block.statements.is_empty() {
                    return;
                }
                block.span.start
            }
            NodeRef::Class(class) => {
                match brace_offset(context, class.span.start, class.span.end) {
                    Some(offset) => offset,
                    None => return,
                }
            }
            _ => return,
        };
        let source = context.source.text();
        if self.ignore_empty_block
            && source
                .get(offset + 1..)
                .is_some_and(|rest| rest.trim_start().starts_with('}'))
        {
            return;
        }
        if self.check_closure_map_entry_value == Some(false)
            && source
                .get(..offset)
                .is_some_and(|text| text.trim_end().ends_with(':'))
        {
            return;
        }
        let Some(after) = source
            .get(offset + 1..)
            .and_then(|rest| rest.chars().next())
        else {
            return;
        };
        if after.is_whitespace() {
            return;
        }
        report_line(
            context,
            sink,
            line_of(context, offset),
            "The opening brace is not followed by a space or whitespace",
        );
    }
}

/// Flags block braces that are not followed by whitespace.
#[derive(Default)]
pub struct SpaceAfterClosingBraceRule {
    collection_depth: usize,
}

impl Rule for SpaceAfterClosingBraceRule {}

impl AstRule for SpaceAfterClosingBraceRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block)
            .union(NodeMask::of(NodeKind::Class))
            .union(NodeMask::of(NodeKind::Expr))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node
            && matches!(expr.kind, ExprKind::List(_) | ExprKind::Map(_))
        {
            self.collection_depth += 1;
            return;
        }
        let (start, end, statements_empty) = match node {
            NodeRef::Block(block) => (
                block.span.start,
                block.span.end,
                block.statements.is_empty(),
            ),
            NodeRef::Class(class) => (class.span.start, class.span.end, class.members.is_empty()),
            _ => return,
        };
        if self.collection_depth > 0 {
            return;
        }
        let source = context.source.text();
        let Some(after) = source.get(end..).and_then(|rest| rest.chars().next()) else {
            return;
        };
        if after.is_whitespace() || after == ')' || after == ';' || after == ',' {
            return;
        }
        if statements_empty
            && source
                .get(..start)
                .and_then(|prefix| prefix.split_whitespace().next_back())
                .is_some_and(|word| word == "try")
        {
            return;
        }
        let line = line_of(context, start);
        report_line(
            context,
            sink,
            line,
            "The closing brace is not followed by a space or whitespace",
        );
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node
            && matches!(expr.kind, ExprKind::List(_) | ExprKind::Map(_))
        {
            self.collection_depth = self.collection_depth.saturating_sub(1);
        }
    }
}

/// Flags block braces that are not preceded by whitespace.
#[derive(Default)]
pub struct SpaceBeforeClosingBraceRule {
    collection_depth: usize,
    ignore_empty_block: bool,
    check_closure_map_entry_value: Option<bool>,
}

impl Rule for SpaceBeforeClosingBraceRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        self.ignore_empty_block = properties
            .get("ignoreEmptyBlock")
            .is_some_and(|value| value == "true");
        self.check_closure_map_entry_value = properties
            .get("checkClosureMapEntryValue")
            .map(|value| value != "false");
        Ok(())
    }
}

impl AstRule for SpaceBeforeClosingBraceRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block)
            .union(NodeMask::of(NodeKind::Class))
            .union(NodeMask::of(NodeKind::Expr))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node
            && matches!(expr.kind, ExprKind::List(_) | ExprKind::Map(_))
        {
            self.collection_depth += 1;
            return;
        }
        let (start, end, empty) = match node {
            NodeRef::Block(block) => (
                block.span.start,
                block.span.end,
                block.statements.is_empty(),
            ),
            NodeRef::Class(class) => (class.span.start, class.span.end, class.members.is_empty()),
            _ => return,
        };
        if self.collection_depth > 0 && self.check_closure_map_entry_value == Some(false) {
            return;
        }
        if self.ignore_empty_block && empty {
            return;
        }
        let source = context.source.text();
        let Some(before) = source
            .get(..end.saturating_sub(1))
            .and_then(|text| text.chars().next_back())
        else {
            return;
        };
        if before.is_whitespace() || before == '(' {
            return;
        }
        report_line(
            context,
            sink,
            line_of(context, start),
            "The closing brace is not preceded by a space or whitespace",
        );
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if let NodeRef::Expr(expr) = node
            && matches!(expr.kind, ExprKind::List(_) | ExprKind::Map(_))
        {
            self.collection_depth = self.collection_depth.saturating_sub(1);
        }
    }
}

/// Flags a block brace that is not preceded by whitespace.
#[derive(Default)]
pub struct SpaceBeforeOpeningBraceRule {
    check_closure_map_entry_value: Option<bool>,
}

impl Rule for SpaceBeforeOpeningBraceRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        self.check_closure_map_entry_value = properties
            .get("checkClosureMapEntryValue")
            .map(|value| value != "false");
        Ok(())
    }
}

impl AstRule for SpaceBeforeOpeningBraceRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Block).union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let start = match node {
            NodeRef::Block(block) => block.span.start,
            NodeRef::Class(class) => match class.span.range().end.checked_sub(1) {
                Some(_) => match brace_offset(context, class.span.start, class.span.end) {
                    Some(offset) => offset,
                    None => return,
                },
                None => return,
            },
            _ => return,
        };
        let source = context.source.text();
        let Some(before) = source
            .get(..start)
            .and_then(|text| text.chars().next_back())
        else {
            return;
        };
        if before.is_whitespace()
            || matches!(before, '(' | '{' | '$' | '[' | ',')
            || (before == ':' && self.check_closure_map_entry_value == Some(false))
        {
            return;
        }
        report_line(
            context,
            sink,
            line_of(context, start),
            "The opening brace is not preceded by a space or whitespace",
        );
    }
}

/// Returns the offset of the first `{` in a span.
fn brace_offset(context: &FileContext<'_>, start: usize, end: usize) -> Option<usize> {
    let text = context.source.text().get(start..end)?;
    text.find('{').map(|index| start + index)
}

/// Flags unnecessary whitespace inside parentheses.
#[derive(Default)]
pub struct SpaceInsideParenthesesRule {
    reported: std::collections::BTreeSet<usize>,
}

impl Rule for SpaceInsideParenthesesRule {}

impl TokenRule for SpaceInsideParenthesesRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let source = context.source.text();
        for (index, token) in context.tokens.iter().enumerate() {
            let (neighbour, message) = match token.kind {
                TokenKind::LeftParen => (context.tokens.get(index + 1), "after"),
                TokenKind::RightParen => (
                    index.checked_sub(1).and_then(|at| context.tokens.get(at)),
                    "before",
                ),
                _ => continue,
            };
            let Some(neighbour) = neighbour else {
                continue;
            };
            if matches!(neighbour.kind, TokenKind::Newline | TokenKind::Eof) {
                continue;
            }
            let spacing = if message == "after" {
                gap(source, token.span.end, neighbour.span.start)
            } else {
                gap(source, neighbour.span.end, token.span.start)
            };
            if spacing.is_empty() {
                continue;
            }
            if !self.reported.insert(line_of(context, token.span.start)) {
                continue;
            }
            report_line(
                context,
                sink,
                line_of(context, token.span.start),
                "The parentheses contain whitespace directly inside the delimiter",
            );
        }
    }
}

/// Flags binary operators without surrounding whitespace.
#[derive(Default)]
pub struct SpaceAroundOperatorRule {
    ternary_depth: usize,
    paren_depth: usize,
    ignore_parameter_default: Option<bool>,
}

impl Rule for SpaceAroundOperatorRule {
    fn configure(&mut self, properties: &crate::rule::RuleProperties) -> Result<(), String> {
        self.ignore_parameter_default = properties
            .get("ignoreParameterDefaultValueAssignments")
            .map(|value| value != "false");
        Ok(())
    }
}

impl TokenRule for SpaceAroundOperatorRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let source = context.source.text();
        for (index, token) in context.tokens.iter().enumerate() {
            match token.kind {
                TokenKind::LeftParen => {
                    self.paren_depth += 1;
                    continue;
                }
                TokenKind::RightParen => {
                    self.paren_depth = self.paren_depth.saturating_sub(1);
                    continue;
                }
                _ => {}
            }
            if token.kind == TokenKind::Question {
                let (Some(previous), Some(next)) = (
                    index.checked_sub(1).and_then(|at| context.tokens.get(at)),
                    context.tokens.get(index + 1),
                ) else {
                    continue;
                };
                if !can_end_expression(previous.kind) {
                    continue;
                }
                let before = gap(source, previous.span.end, token.span.start);
                let after = gap(source, token.span.end, next.span.start);
                let before_ok = !before.is_empty() || previous.kind == TokenKind::Newline;
                let after_ok = !after.is_empty() || next.kind == TokenKind::Newline;
                if !(before_ok && after_ok) {
                    report_line(
                        context,
                        sink,
                        line_of(context, token.span.start),
                        "The operator is not surrounded by whitespace",
                    );
                }
                self.ternary_depth += 1;
                continue;
            }
            if token.kind == TokenKind::Colon && self.ternary_depth > 0 {
                let (Some(previous), Some(next)) = (
                    index.checked_sub(1).and_then(|at| context.tokens.get(at)),
                    context.tokens.get(index + 1),
                ) else {
                    continue;
                };
                let before = gap(source, previous.span.end, token.span.start);
                let after = gap(source, token.span.end, next.span.start);
                let before_ok = !before.is_empty() || previous.kind == TokenKind::Newline;
                let after_ok = !after.is_empty() || next.kind == TokenKind::Newline;
                if !(before_ok && after_ok) {
                    report_line(
                        context,
                        sink,
                        line_of(context, token.span.start),
                        "The operator is not surrounded by whitespace",
                    );
                }
                self.ternary_depth = self.ternary_depth.saturating_sub(1);
                continue;
            }
            if !is_binary_operator(token.kind) {
                continue;
            }
            if token.kind == TokenKind::Assign
                && self.paren_depth > 0
                && self.ignore_parameter_default != Some(false)
                && index >= 2
                && context.tokens[index - 1].kind == TokenKind::Ident
                && matches!(
                    context.tokens[index - 2].kind,
                    TokenKind::Ident | TokenKind::Def
                )
            {
                continue;
            }
            let (Some(previous), Some(next)) = (
                index.checked_sub(1).and_then(|at| context.tokens.get(at)),
                context.tokens.get(index + 1),
            ) else {
                continue;
            };
            // An operator in prefix position is unary, and unary operators carry no
            // spaces by design: `-x`, `!ready`, `a * -b`.
            if !can_end_expression(previous.kind) {
                continue;
            }
            let before = gap(source, previous.span.end, token.span.start);
            let after = gap(source, token.span.end, next.span.start);
            let before_ok = !before.is_empty() || previous.kind == TokenKind::Newline;
            let after_ok = !after.is_empty() || next.kind == TokenKind::Newline;
            if before_ok && after_ok {
                continue;
            }
            report_line(
                context,
                sink,
                line_of(context, token.span.start),
                "The operator is not surrounded by whitespace",
            );
        }
    }
}

/// Whether a token can be the left operand of a binary operator.
fn can_end_expression(kind: TokenKind) -> bool {
    !matches!(
        kind,
        TokenKind::LeftParen
            | TokenKind::LeftBracket
            | TokenKind::LeftBrace
            | TokenKind::Comma
            | TokenKind::Colon
            | TokenKind::Question
            | TokenKind::Assign
            | TokenKind::Semicolon
            | TokenKind::Newline
            | TokenKind::Return
            | TokenKind::Arrow
    ) && !is_binary_operator(kind)
}

fn is_binary_operator(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::Assign
            | TokenKind::Eq
            | TokenKind::NotEq
            | TokenKind::Lt
            | TokenKind::Le
            | TokenKind::Gt
            | TokenKind::Ge
            | TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::Amp
            | TokenKind::Pipe
            | TokenKind::Caret
            | TokenKind::ShiftLeft
            | TokenKind::ShiftRight
            | TokenKind::Elvis
    )
}
