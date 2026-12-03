//! `CodeNarc` convention rules about declarations and characters.

use std::collections::BTreeSet;

use groovylint_core::Severity;
use groovylint_syntax::ast::{AssignOp, Expr, ExprKind, Item, Literal, MethodDecl, Param, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    AstRule, Category, DiagnosticSink, FileContext, FileRule, NodeKind, NodeMask, NodeRef, Rule,
    RuleMeta, RuleProperties,
};
use crate::rules::util::{ClassStack, unparen};

/// Flags source files containing tab characters.
pub struct NoTabCharacterRule;

impl Rule for NoTabCharacterRule {}

impl FileRule for NoTabCharacterRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let text = context.source.text();
        let Some(index) = text.find('\t') else {
            return;
        };
        let Some(span) = context
            .source
            .line_span(context.source.line_col(index).line)
        else {
            return;
        };
        sink.report(span, "The tab character is not allowed in source files");
    }
}

/// Flags `long` literals written with a lower-case `l` suffix.
pub struct LongLiteralWithLowerCaseLRule;

impl Rule for LongLiteralWithLowerCaseLRule {}

impl AstRule for LongLiteralWithLowerCaseLRule {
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
        let ExprKind::Literal(Literal::Number(text)) = &expr.kind else {
            return;
        };
        let Some(value) = text.strip_suffix('l') else {
            return;
        };
        sink.report(
            expr.span,
            format!("The literal {value}l should be rewritten {value}L"),
        );
    }
}

/// Flags `def` on declarations, methods, parameters and fields.
#[derive(Default)]
pub struct NoDefRule {
    classes: ClassStack,
    exclude: Option<regex::Regex>,
}

impl Rule for NoDefRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.exclude = properties
            .get("excludeRegex")
            .map(|value| regex::Regex::new(value))
            .transpose()
            .map_err(|error| format!("invalid excludeRegex: {error}"))?;
        Ok(())
    }
}

impl AstRule for NoDefRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::VarDecl)
            .union(NodeMask::of(NodeKind::Method))
            .union(NodeMask::of(NodeKind::Field))
            .union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(_) => self.classes.enter(node),
            NodeRef::Stmt(Stmt::VarDecl(decl)) if decl.type_name.is_none() => {
                if !self.is_excluded(&decl.name) {
                    sink.report(decl.span, "def for declaration should not be used");
                }
            }
            NodeRef::Field(field) if field.type_name.is_none() => {
                if !self.is_excluded(&field.name) {
                    sink.report(field.span, "def should not be used for field type");
                }
            }
            NodeRef::Method(method) => {
                let text = context
                    .source
                    .text()
                    .get(method.span.range())
                    .unwrap_or_default();
                if self.is_excluded(&method.name)
                    || self
                        .exclude
                        .as_ref()
                        .is_some_and(|pattern| pattern.is_match(text))
                {
                    return;
                }
                if self.is_constructor(method) {
                    report_dynamic_parameters(method, sink, self.exclude.as_ref());
                    return;
                }
                report_dynamic_method(method, sink, self.exclude.as_ref());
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
            self.classes.exit(node);
        }
    }
}

impl NoDefRule {
    fn is_constructor(&self, method: &MethodDecl) -> bool {
        method.name == self.classes.current()
    }

    fn is_excluded(&self, name: &str) -> bool {
        self.exclude
            .as_ref()
            .is_some_and(|pattern| pattern.is_match(name))
    }
}

fn report_dynamic_method(
    method: &MethodDecl,
    sink: &mut DiagnosticSink<'_>,
    exclude: Option<&regex::Regex>,
) {
    // `CodeNarc` reports any method without a declared return type, including
    // abstract/interface methods (`@MappingTarget void`-style declarations).
    if method.return_type.is_none() {
        sink.report(method.span, "def for method return type should not be used");
    }
    report_dynamic_parameters(method, sink, exclude);
}

fn report_dynamic_parameters(
    method: &MethodDecl,
    sink: &mut DiagnosticSink<'_>,
    exclude: Option<&regex::Regex>,
) {
    for param in &method.params {
        if !exclude.is_some_and(|pattern| pattern.is_match(&param.name)) {
            report_dynamic_parameter(param, sink);
        }
    }
}

fn report_dynamic_parameter(param: &Param, sink: &mut DiagnosticSink<'_>) {
    if param.type_name.is_some() {
        return;
    }
    sink.report(
        param.span,
        "def for method parameter type should not be used",
    );
}

/// Flags declarations without an explicit type.
pub struct VariableTypeRequiredRule {
    ignored_names: WildcardList,
}

impl Default for VariableTypeRequiredRule {
    fn default() -> Self {
        Self {
            ignored_names: WildcardList::new(""),
        }
    }
}

impl Rule for VariableTypeRequiredRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let pattern = properties
            .get("ignoreVariableNames")
            .map_or("", String::as_str);
        self.ignored_names = WildcardList::new(pattern);
        Ok(())
    }
}

impl AstRule for VariableTypeRequiredRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::VarDecl)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Stmt(Stmt::VarDecl(decl)) = node else {
            return;
        };
        if decl.type_name.is_some() || self.ignored_names.matches(&decl.name) {
            return;
        }
        sink.report(
            decl.span,
            format!("The type is not specified for variable \"{}\"", decl.name),
        );
    }
}

/// Flags fields without an explicit type.
pub struct FieldTypeRequiredRule {
    ignored_names: WildcardList,
}

impl Default for FieldTypeRequiredRule {
    fn default() -> Self {
        Self {
            ignored_names: WildcardList::new(""),
        }
    }
}

impl Rule for FieldTypeRequiredRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let pattern = properties
            .get("ignoreFieldNames")
            .map_or("", String::as_str);
        self.ignored_names = WildcardList::new(pattern);
        Ok(())
    }
}

impl AstRule for FieldTypeRequiredRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Field)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Field(field) = node else {
            return;
        };
        if field.type_name.is_some() || self.ignored_names.matches(&field.name) {
            return;
        }
        sink.report(
            field.span,
            format!("The type is not specified for field \"{}\"", field.name),
        );
    }
}

/// Flags methods without an explicit return type.
pub struct MethodReturnTypeRequiredRule {
    ignored_names: WildcardList,
    classes: ClassStack,
}

impl Default for MethodReturnTypeRequiredRule {
    fn default() -> Self {
        Self {
            ignored_names: WildcardList::new(""),
            classes: ClassStack::default(),
        }
    }
}

impl Rule for MethodReturnTypeRequiredRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let pattern = properties
            .get("ignoreMethodNames")
            .map_or("", String::as_str);
        self.ignored_names = WildcardList::new(pattern);
        Ok(())
    }
}

impl AstRule for MethodReturnTypeRequiredRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method).union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.classes.enter(node);
            return;
        }
        let NodeRef::Method(method) = node else {
            return;
        };
        if method.name == self.classes.current() {
            return;
        }
        if method.return_type.is_some() || self.ignored_names.matches(&method.name) {
            return;
        }
        sink.report(
            method.span,
            format!("Method \"{}\" has a dynamic return type", method.name),
        );
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        if matches!(node, NodeRef::Class(_)) {
            self.classes.exit(node);
        }
    }
}

/// Flags method parameters without an explicit type.
pub struct MethodParameterTypeRequiredRule {
    ignored_names: WildcardList,
}

impl Default for MethodParameterTypeRequiredRule {
    fn default() -> Self {
        Self {
            ignored_names: WildcardList::new(""),
        }
    }
}

impl Rule for MethodParameterTypeRequiredRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let pattern = properties
            .get("ignoreMethodParameterNames")
            .map_or("", String::as_str);
        self.ignored_names = WildcardList::new(pattern);
        Ok(())
    }
}

impl AstRule for MethodParameterTypeRequiredRule {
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
        for param in &method.params {
            if param.type_name.is_some() || self.ignored_names.matches(&param.name) {
                continue;
            }
            sink.report(
                param.span,
                format!(
                    "Parameter \"{}\" of method \"{}\" is dynamically typed",
                    param.name, method.name
                ),
            );
        }
    }
}

/// A comma-separated list of `*` wildcard patterns.
struct WildcardList {
    patterns: Vec<String>,
}

impl WildcardList {
    fn new(pattern: &str) -> Self {
        let patterns = pattern
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(ToString::to_string)
            .collect();
        Self { patterns }
    }

    fn matches(&self, name: &str) -> bool {
        self.patterns
            .iter()
            .any(|pattern| wildcard_match(pattern, name))
    }
}

/// Matches `name` against a `*` wildcard pattern.
fn wildcard_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }

    let Some(first) = parts.first() else {
        return false;
    };
    if !name.starts_with(first) {
        return false;
    }
    let Some(last) = parts.last() else {
        return false;
    };
    if !name.ends_with(last) {
        return false;
    }

    let mut remaining = &name[first.len()..];
    for part in &parts[1..parts.len() - 1] {
        let Some(index) = remaining.find(part) else {
            return false;
        };
        remaining = &remaining[index + part.len()..];
    }
    true
}

/// Descriptors for convention rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "NoTabCharacter",
                "org.codenarc.rule.convention.NoTabCharacterRule",
                Category::Convention,
                Severity::Info,
                "Checks for tab characters in source files.",
            ),
            || RuleInstanceImpl::File(Box::new(NoTabCharacterRule)),
        ),
        descriptor(
            RuleMeta::new(
                "LongLiteralWithLowerCaseL",
                "org.codenarc.rule.convention.LongLiteralWithLowerCaseLRule",
                Category::Convention,
                Severity::Warning,
                "Checks for long literals written with a lower case `l`.",
            ),
            || RuleInstanceImpl::Ast(Box::new(LongLiteralWithLowerCaseLRule)),
        ),
        descriptor(
            RuleMeta::new(
                "NoDef",
                "org.codenarc.rule.convention.NoDefRule",
                Category::Convention,
                Severity::Info,
                "Checks for `def` declarations.",
            ),
            || RuleInstanceImpl::Ast(Box::new(NoDefRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "VariableTypeRequired",
                "org.codenarc.rule.convention.VariableTypeRequiredRule",
                Category::Convention,
                Severity::Info,
                "Checks for variables without a declared type.",
            ),
            || RuleInstanceImpl::Ast(Box::new(VariableTypeRequiredRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "FieldTypeRequired",
                "org.codenarc.rule.convention.FieldTypeRequiredRule",
                Category::Convention,
                Severity::Info,
                "Checks for fields without a declared type.",
            ),
            || RuleInstanceImpl::Ast(Box::new(FieldTypeRequiredRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "MethodReturnTypeRequired",
                "org.codenarc.rule.convention.MethodReturnTypeRequiredRule",
                Category::Convention,
                Severity::Info,
                "Checks for methods without a declared return type.",
            ),
            || RuleInstanceImpl::Ast(Box::new(MethodReturnTypeRequiredRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "MethodParameterTypeRequired",
                "org.codenarc.rule.convention.MethodParameterTypeRequired",
                Category::Convention,
                Severity::Info,
                "Checks for method parameters without a declared type.",
            ),
            || RuleInstanceImpl::Ast(Box::new(MethodParameterTypeRequiredRule::default())),
        ),
    ]
}

/// Flags non-void methods that do not end in an explicit `return`.
#[derive(Default)]
pub struct ImplicitReturnStatementRule {
    classes: ClassStack,
}

impl Rule for ImplicitReturnStatementRule {}

impl AstRule for ImplicitReturnStatementRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Method).union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(_) => self.classes.enter(node),
            NodeRef::Method(method) => {
                let Some(return_type) = &method.return_type else {
                    return;
                };
                if return_type == "void" {
                    return;
                }
                let Some(body) = &method.body else {
                    return;
                };
                if ends_with_explicit_exit(&body.statements) {
                    return;
                }
                sink.report(
                    method.span,
                    format!(
                        "The method {} in class {} is missing an explicit return",
                        method.name,
                        self.classes.current()
                    ),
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
            self.classes.exit(node);
        }
    }
}

/// Returns whether a block's statements end in something that exits the method.
fn ends_with_explicit_exit(statements: &[Stmt]) -> bool {
    let Some(last) = statements.last() else {
        return false;
    };
    match last {
        Stmt::Return(_)
        | Stmt::Throw(_)
        | Stmt::If(_)
        | Stmt::For(_)
        | Stmt::ForEach(_)
        | Stmt::While(_)
        | Stmt::DoWhile(_)
        | Stmt::Switch(_)
        | Stmt::Synchronized(_)
        | Stmt::Try(_) => true,
        Stmt::Block(block) => {
            block.statements.is_empty() || matches!(block.statements.last(), Some(Stmt::Try(_)))
        }
        _ => false,
    }
}

/// Flags assignments to a method or closure parameter.
#[derive(Default)]
pub struct ParameterReassignmentRule {
    classes: ClassStack,
    method_params: Vec<String>,
    closure_params: Vec<Vec<String>>,
}

impl Rule for ParameterReassignmentRule {}

impl ParameterReassignmentRule {
    fn is_parameter(&self, name: &str) -> bool {
        if self.method_params.iter().any(|param| param == name) {
            return true;
        }
        self.closure_params
            .iter()
            .any(|params| params.iter().any(|param| param == name))
    }
}

impl AstRule for ParameterReassignmentRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
            .union(NodeMask::of(NodeKind::Method))
            .union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(_) => self.classes.enter(node),
            NodeRef::Method(method) => {
                self.closure_params.clear();
                self.method_params = method
                    .params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect();
            }
            NodeRef::Expr(expr) => match &expr.kind {
                ExprKind::Closure { params, .. } => {
                    let names = params.iter().map(|param| param.name.clone()).collect();
                    self.closure_params.push(names);
                }
                ExprKind::Assign {
                    target,
                    op: AssignOp::Assign,
                    ..
                } => {
                    let ExprKind::Variable(name) = &target.kind else {
                        return;
                    };
                    if !self.is_parameter(name) {
                        return;
                    }
                    sink.report(
                        expr.span,
                        format!(
                            "The method parameter [{}] in class {} was reassigned. Use a temporary variable instead.",
                            name,
                            self.classes.current()
                        ),
                    );
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn exit(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        _sink: &mut DiagnosticSink<'_>,
    ) {
        match node {
            NodeRef::Class(_) => self.classes.exit(node),
            NodeRef::Method(_) => {
                self.method_params.clear();
                self.closure_params.clear();
            }
            NodeRef::Expr(expr) => {
                if matches!(expr.kind, ExprKind::Closure { .. }) {
                    self.closure_params.pop();
                }
            }
            _ => {}
        }
    }
}

/// Flags uses of `double`/`Double`, or of `float`/`Float`.
pub struct FloatingPointTypeRule {
    type_names: &'static [&'static str],
    short_name: &'static str,
    classes: ClassStack,
}

impl Rule for FloatingPointTypeRule {}

impl FloatingPointTypeRule {
    fn matches(&self, type_name: Option<&str>) -> bool {
        let Some(type_name) = type_name else {
            return false;
        };
        self.type_names.contains(&type_name)
    }
}

impl AstRule for FloatingPointTypeRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Field)
            .union(NodeMask::of(NodeKind::Method))
            .union(NodeMask::of(NodeKind::VarDecl))
            .union(NodeMask::of(NodeKind::Class))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let name = self.short_name;
        match node {
            NodeRef::Class(_) => self.classes.enter(node),
            NodeRef::Field(field) => {
                if self.matches(field.type_name.as_deref()) {
                    sink.report(
                        field.span,
                        format!(
                            "The field {} in class {} is of type {name}. Prefer using BigDecimal.",
                            field.name,
                            self.classes.current()
                        ),
                    );
                }
            }
            NodeRef::Stmt(Stmt::VarDecl(decl)) => {
                if self.matches(decl.type_name.as_deref()) {
                    sink.report(
                        decl.span,
                        format!(
                            "The variable {} in class {} is of type {name}. Prefer using BigDecimal.",
                            decl.name,
                            self.classes.current()
                        ),
                    );
                }
            }
            NodeRef::Method(method) => {
                if self.matches(method.return_type.as_deref()) {
                    sink.report(
                        method.span,
                        format!(
                            "The method {} in class {} has a return type of {name}. Prefer using BigDecimal.",
                            method.name,
                            self.classes.current()
                        ),
                    );
                }
                for param in &method.params {
                    if !self.matches(param.type_name.as_deref()) {
                        continue;
                    }
                    sink.report(
                        param.span,
                        format!(
                            "The parameter named {} in method {} of class {} is of type {name}. Prefer using BigDecimal.",
                            param.name,
                            method.name,
                            self.classes.current()
                        ),
                    );
                }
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
            self.classes.exit(node);
        }
    }
}

/// Flags public methods declared after non-public methods.
#[derive(Default)]
pub struct PublicMethodsBeforeNonPublicMethodsRule {
    ignored: Vec<String>,
}

impl Rule for PublicMethodsBeforeNonPublicMethodsRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.ignored = properties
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

impl FileRule for PublicMethodsBeforeNonPublicMethodsRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            check_public_method_order(item, &self.ignored, sink);
        }
    }
}

fn check_public_method_order(item: &Item, ignored: &[String], sink: &mut DiagnosticSink<'_>) {
    if let Item::Class(class) = item {
        let mut saw_non_public = false;
        for member in &class.members {
            if let Item::Method(method) = member {
                if ignored
                    .iter()
                    .any(|pattern| crate::rules::types::wildcard_matches(pattern, &method.name))
                {
                    continue;
                }
                let public = method.is_public || (!method.is_private && !method.is_protected);
                if public && saw_non_public {
                    sink.report(
                        method.span,
                        format!(
                            "The public method {} is declared after a non-public method",
                            method.name
                        ),
                    );
                } else if !public {
                    saw_non_public = true;
                }
            }
        }
        for member in &class.members {
            check_public_method_order(member, ignored, sink);
        }
    }
}

/// Flags static fields declared after instance fields.
pub struct StaticFieldsBeforeInstanceFieldsRule;

impl Rule for StaticFieldsBeforeInstanceFieldsRule {}

impl FileRule for StaticFieldsBeforeInstanceFieldsRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            check_static_field_order(item, sink);
        }
    }
}

fn check_static_field_order(item: &Item, sink: &mut DiagnosticSink<'_>) {
    if let Item::Class(class) = item {
        let mut saw_instance = false;
        for member in &class.members {
            if let Item::Field(field) = member {
                if !field.is_static {
                    saw_instance = true;
                } else if saw_instance {
                    sink.report(
                        field.span,
                        format!(
                            "The static field {} is declared after an instance field",
                            field.name
                        ),
                    );
                }
            }
        }
        for member in &class.members {
            check_static_field_order(member, sink);
        }
    }
}

/// Flags static methods declared after instance methods of the same visibility.
#[derive(Default)]
pub struct StaticMethodsBeforeInstanceMethodsRule {
    ignored: Vec<String>,
}

impl Rule for StaticMethodsBeforeInstanceMethodsRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("ignoreMethodNames") {
            self.ignored = value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToString::to_string)
                .collect();
        }
        Ok(())
    }
}

impl FileRule for StaticMethodsBeforeInstanceMethodsRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            check_static_method_order(item, &self.ignored, sink);
        }
    }
}

fn visibility(method: &MethodDecl) -> u8 {
    if method.is_private {
        0
    } else if method.is_protected {
        1
    } else {
        2
    }
}

fn check_static_method_order(item: &Item, ignored: &[String], sink: &mut DiagnosticSink<'_>) {
    if let Item::Class(class) = item {
        let mut saw_instance = [false; 3];
        for member in &class.members {
            if let Item::Method(method) = member {
                let skipped = ignored
                    .iter()
                    .any(|pattern| crate::rules::types::wildcard_matches(&method.name, pattern));
                if skipped {
                    continue;
                }
                let level = visibility(method) as usize;
                if method.is_static {
                    if saw_instance[level] {
                        sink.report(
                            method.span,
                            format!(
                                "The static method {} is declared after an instance method",
                                method.name
                            ),
                        );
                    }
                } else {
                    saw_instance[level] = true;
                }
            }
        }
        for member in &class.members {
            check_static_method_order(member, ignored, sink);
        }
    }
}

/// Flags if statements whose branches are simple return/expression values.
pub struct IfStatementCouldBeTernaryRule;

impl Rule for IfStatementCouldBeTernaryRule {}

impl AstRule for IfStatementCouldBeTernaryRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::If)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Stmt(Stmt::If(if_stmt)) = node else {
            return;
        };
        let Some(else_branch) = &if_stmt.else_branch else {
            return;
        };
        if branch_value(&if_stmt.then_branch).is_some() && branch_value(else_branch).is_some() {
            sink.report(
                if_stmt.span,
                "The if statement can be rewritten using the ternary operator",
            );
        }
    }
}

fn branch_value(stmt: &Stmt) -> Option<&Expr> {
    match stmt {
        Stmt::Return(ret) => ret.value.as_ref(),
        Stmt::Expr(expr) => Some(expr),
        Stmt::Block(block) if block.statements.len() == 1 => branch_value(&block.statements[0]),
        _ => None,
    }
}

/// Flags if/else-if chains that compare one value for equality.
pub struct CouldBeSwitchStatementRule;

impl Rule for CouldBeSwitchStatementRule {}

impl FileRule for CouldBeSwitchStatementRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let mut visitor = SwitchCandidateVisitor {
            sink,
            source: context.source.text(),
        };
        // Script-level statements are not inside a block, so they are sequenced here.
        let mut sequence: Vec<&Stmt> = Vec::new();
        for item in &context.script.items {
            if let Item::Statement(statement) = item {
                sequence.push(statement);
                continue;
            }
            visitor.check_statements(&sequence);
            sequence.clear();
        }
        visitor.check_statements(&sequence);
        crate::traverse::walk_script(context.script, &mut visitor);
    }
}

/// Counts consecutive `if` statements that test the same subject.
///
/// `CodeNarc` reports once four of them line up, on the line of the first
/// condition; any other statement resets the count.
struct SwitchCandidateVisitor<'a, 'b> {
    sink: &'a mut DiagnosticSink<'b>,
    source: &'a str,
}

impl SwitchCandidateVisitor<'_, '_> {
    fn check_block(&mut self, block: &groovylint_syntax::ast::Block) {
        self.check_statements(&block.statements.iter().collect::<Vec<_>>());
    }

    fn check_statements(&mut self, statements: &[&Stmt]) {
        let mut subject: Option<String> = None;
        let mut count = 0;
        let mut first: Option<groovylint_core::Span> = None;
        for statement in statements {
            let mut current: Option<&Stmt> = Some(*statement);
            let mut is_if = false;
            while let Some(Stmt::If(if_stmt)) = current {
                is_if = true;
                match equality_subject(&if_stmt.condition, self.source) {
                    Some(next) if subject.as_deref() == Some(next.as_str()) => {
                        count += 1;
                    }
                    Some(next) => {
                        subject = Some(next);
                        count = 1;
                        first = Some(if_stmt.condition.span);
                    }
                    None => {
                        subject = None;
                        count = 0;
                        first = None;
                    }
                }
                if count > 2
                    && let Some(span) = first
                {
                    self.sink.report(
                        span,
                        "The if/else-if chain can be rewritten as a switch statement",
                    );
                    count = 0;
                    subject = None;
                    first = None;
                }
                current = if_stmt.else_branch.as_deref();
            }
            if !is_if {
                subject = None;
                count = 0;
                first = None;
            }
        }
    }
}

impl crate::traverse::AstVisitor for SwitchCandidateVisitor<'_, '_> {
    fn enter(&mut self, node: NodeRef<'_>) {
        if let NodeRef::Stmt(Stmt::Block(block)) = node {
            self.check_block(block);
        }
    }

    fn exit(&mut self, _node: NodeRef<'_>) {}
}

/// The subject an `if` compares, for the operators a `switch` can replace.
fn equality_subject(expr: &Expr, source: &str) -> Option<String> {
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        return None;
    };
    if !matches!(
        op,
        groovylint_syntax::ast::BinaryOp::Eq | groovylint_syntax::ast::BinaryOp::InstanceOf
    ) {
        return None;
    }
    Some(crate::rules::util::expr_text(left, source))
}

/// Flags uses of `java.util.Date`.
pub struct NoJavaUtilDateRule;

impl Rule for NoJavaUtilDateRule {}

#[allow(clippy::items_after_statements)]
impl FileRule for NoJavaUtilDateRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let shadowed = context.script.imports.iter().any(|import| {
            import.path.ends_with(".Date")
                && import.path != "java.util.Date"
                && import.alias.as_deref().is_none_or(|alias| alias == "Date")
        });
        let is_date = |name: Option<&str>| {
            name.is_some_and(|name| {
                let name = name.rsplit('.').next().unwrap_or(name);
                (name == "Date" && !shadowed) || name == "java.util.Date"
            })
        };
        struct Visitor<'a, 'b> {
            sink: &'a mut DiagnosticSink<'b>,
            shadowed: bool,
        }
        impl Visitor<'_, '_> {
            fn is_date(&self, name: Option<&str>) -> bool {
                name.is_some_and(|name| {
                    name == "java.util.Date"
                        || (name.rsplit('.').next().unwrap_or(name) == "Date" && !self.shadowed)
                })
            }
            fn report_var(
                &mut self,
                name: &str,
                type_name: Option<&str>,
                init: Option<&Expr>,
                span: groovylint_core::Span,
            ) {
                let init_date = init.is_some_and(|init| {
                    matches!(&unparen(init).kind, ExprKind::New { type_name, .. } if self.is_date(Some(type_name)))
                });
                if self.is_date(type_name) || init_date {
                    self.sink.report(
                        span,
                        format!("The variable {name} is of type java.util.Date. Prefer using BigDecimal."),
                    );
                }
            }
        }
        impl crate::traverse::AstVisitor for Visitor<'_, '_> {
            fn enter(&mut self, node: NodeRef<'_>) {
                match node {
                    NodeRef::Stmt(Stmt::VarDecl(decl)) => {
                        self.report_var(
                            &decl.name,
                            decl.type_name.as_deref(),
                            decl.init.as_ref(),
                            decl.span,
                        );
                    }
                    NodeRef::Field(field) => {
                        self.report_var(
                            &field.name,
                            field.type_name.as_deref(),
                            field.init.as_ref(),
                            field.span,
                        );
                    }
                    NodeRef::Expr(expr) => {
                        if let ExprKind::Call {
                            receiver: Some(receiver),
                            name,
                            ..
                        } = &expr.kind
                            && (name == "parse" || name == "UTC")
                            && matches!(&unparen(receiver).kind, ExprKind::Variable(name) if self.is_date(Some(name)))
                        {
                            self.sink.report(
                                expr.span,
                                "java.util.Date usage. Prefer using BigDecimal.",
                            );
                        }
                    }
                    _ => {}
                }
            }
            fn exit(&mut self, _node: NodeRef<'_>) {}
        }
        let _ = is_date;
        let mut visitor = Visitor { sink, shadowed };
        crate::traverse::walk_script(context.script, &mut visitor);
    }
}

/// Descriptors for the remaining convention rules.
#[must_use]
pub fn more_descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "ImplicitReturnStatement",
                "org.codenarc.rule.convention.ImplicitReturnStatementRule",
                Category::Convention,
                Severity::Info,
                "Checks for methods without an explicit return statement.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ImplicitReturnStatementRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "ParameterReassignment",
                "org.codenarc.rule.convention.ParameterReassignmentRule",
                Category::Convention,
                Severity::Info,
                "Checks for reassigned method parameters.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ParameterReassignmentRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "NoDouble",
                "org.codenarc.rule.convention.NoDoubleRule",
                Category::Convention,
                Severity::Warning,
                "Checks for double and Double types.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(FloatingPointTypeRule {
                    type_names: &["double", "Double", "java.lang.Double"],
                    short_name: "double/Double",
                    classes: ClassStack::default(),
                }))
            },
        ),
        descriptor(
            RuleMeta::new(
                "NoJavaUtilDate",
                "org.codenarc.rule.convention.NoJavaUtilDateRule",
                Category::Convention,
                Severity::Warning,
                "Checks for java.util.Date usage.",
            ),
            || RuleInstanceImpl::File(Box::new(NoJavaUtilDateRule)),
        ),
        descriptor(
            RuleMeta::new(
                "NoFloat",
                "org.codenarc.rule.convention.NoFloatRule",
                Category::Convention,
                Severity::Warning,
                "Checks for float and Float types.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(FloatingPointTypeRule {
                    type_names: &["float", "Float", "java.lang.Float"],
                    short_name: "float/Float",
                    classes: ClassStack::default(),
                }))
            },
        ),
    ]
}

/// Returns whether an expression is a boolean negation.
fn is_negation(expr: &Expr) -> bool {
    use groovylint_syntax::ast::{BinaryOp, UnaryOp};
    matches!(
        &unparen(expr).kind,
        ExprKind::Unary {
            op: UnaryOp::Not,
            ..
        } | ExprKind::Binary {
            op: BinaryOp::NotEq,
            ..
        }
    )
}

/// Returns whether an expression compares against `null`.
fn is_boolean_comparison(expr: &Expr) -> bool {
    let ExprKind::Binary { left, right, .. } = &unparen(expr).kind else {
        return false;
    };
    is_boolean_literal(left.as_ref()) || is_boolean_literal(right.as_ref())
}

fn is_boolean_literal(expr: &Expr) -> bool {
    match &unparen(expr).kind {
        ExprKind::Literal(Literal::Boolean(_)) => true,
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => {
            matches!(&unparen(receiver).kind, ExprKind::Variable(value) if value == "Boolean")
                && matches!(name.as_str(), "TRUE" | "FALSE")
        }
        _ => false,
    }
}

fn is_null_comparison(expr: &Expr) -> bool {
    let ExprKind::Binary { left, right, .. } = &unparen(expr).kind else {
        return false;
    };
    is_null_literal(left.as_ref()) || is_null_literal(right.as_ref())
}

fn is_null_literal(expr: &Expr) -> bool {
    matches!(&expr.kind, ExprKind::Literal(Literal::Null))
}

/// Flags negated conditions inside ternary expressions.
pub struct ConfusingTernaryRule;

impl Rule for ConfusingTernaryRule {}

impl AstRule for ConfusingTernaryRule {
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
        let ExprKind::Ternary {
            is_elvis: _,
            condition,
            ..
        } = &expr.kind
        else {
            return;
        };
        let condition = unparen(condition);
        if !is_negation(condition)
            || is_null_comparison(condition)
            || is_boolean_comparison(condition)
        {
            return;
        }
        let text = crate::rules::util::expr_text(condition, context.source.text());
        sink.report(
            expr.span,
            format!("({text}) is a confusing negation in a ternary expression"),
        );
    }
}

/// Returns whether an expression is a unary `!` negation.
fn is_unary_negation(expr: &Expr) -> bool {
    matches!(
        &expr.kind,
        ExprKind::Unary {
            op: groovylint_syntax::ast::UnaryOp::Not,
            ..
        }
    )
}

/// Flags `if (!condition) ... else ...` statements.
#[derive(Default)]
pub struct InvertedIfElseRule {
    /// Start offsets of the `else if` clauses, which `CodeNarc` never visits.
    else_ifs: BTreeSet<usize>,
}

impl Rule for InvertedIfElseRule {}

impl AstRule for InvertedIfElseRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::If)
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let NodeRef::Stmt(Stmt::If(if_stmt)) = node else {
            return;
        };
        // `CodeNarc` only looks at a literal `else` block and never visits the
        // `else if` of a chain: an `else if` is an `IfStatement`, not a
        // `BlockStatement`, so an inverted `else if` is not reported either.
        let Some(else_branch) = &if_stmt.else_branch else {
            return;
        };
        if matches!(**else_branch, Stmt::If(_)) {
            self.else_ifs.insert(else_branch.span().start);
            return;
        }
        if self.else_ifs.contains(&if_stmt.span.start) {
            return;
        }
        if !is_unary_negation(&if_stmt.condition) {
            return;
        }
        sink.report(
            if_stmt.span,
            "The if statement is inverted; rewrite it with the positive condition",
        );
    }
}

/// Flags uses of an obsolete collection type.
pub struct ObsoleteTypeRule {
    type_name: &'static str,
    replacement: &'static str,
}

impl Rule for ObsoleteTypeRule {}

impl ObsoleteTypeRule {
    fn matches(&self, type_name: &str) -> bool {
        type_name.rsplit('.').next() == Some(self.type_name)
    }
}

impl AstRule for ObsoleteTypeRule {
    fn interests(&self) -> NodeMask {
        NodeMask::of(NodeKind::Expr)
            .union(NodeMask::of(NodeKind::Field))
            .union(NodeMask::of(NodeKind::VarDecl))
            .union(NodeMask::of(NodeKind::Method))
    }

    fn enter(
        &mut self,
        node: NodeRef<'_>,
        _context: &FileContext<'_>,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let message = format!(
            "The java.util.{} class is effectively obsolete. Use {} instead",
            self.type_name, self.replacement
        );
        match node {
            NodeRef::Expr(expr) => {
                if let ExprKind::New { type_name, .. } = &expr.kind
                    && self.matches(type_name)
                {
                    sink.report(expr.span, message);
                }
            }
            NodeRef::Field(field) => {
                if let Some(type_name) = &field.type_name
                    && self.matches(type_name)
                {
                    sink.report(field.span, message);
                }
            }
            NodeRef::Stmt(Stmt::VarDecl(decl)) => {
                if let Some(type_name) = &decl.type_name
                    && self.matches(type_name)
                {
                    sink.report(decl.span, message);
                }
            }
            NodeRef::Method(method) => {
                if let Some(type_name) = &method.return_type
                    && self.matches(type_name)
                {
                    sink.report(method.span, message.clone());
                }
                for param in &method.params {
                    if let Some(type_name) = &param.type_name
                        && self.matches(type_name)
                    {
                        sink.report(param.span, message.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

/// Descriptors for the remaining convention rules.
#[must_use]
pub fn extra_descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "ConfusingTernary",
                "org.codenarc.rule.convention.ConfusingTernaryRule",
                Category::Convention,
                Severity::Warning,
                "Checks for negated conditions in ternary expressions.",
            ),
            || RuleInstanceImpl::Ast(Box::new(ConfusingTernaryRule)),
        ),
        descriptor(
            RuleMeta::new(
                "InvertedIfElse",
                "org.codenarc.rule.convention.InvertedIfElseRule",
                Category::Convention,
                Severity::Warning,
                "Checks for inverted if-else statements.",
            ),
            || RuleInstanceImpl::Ast(Box::new(InvertedIfElseRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "HashtableIsObsolete",
                "org.codenarc.rule.convention.HashtableIsObsoleteRule",
                Category::Convention,
                Severity::Warning,
                "Checks for java.util.Hashtable usage.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(ObsoleteTypeRule {
                    type_name: "Hashtable",
                    replacement: "HashMap or ConcurrentHashMap",
                }))
            },
        ),
        descriptor(
            RuleMeta::new(
                "VectorIsObsolete",
                "org.codenarc.rule.convention.VectorIsObsoleteRule",
                Category::Convention,
                Severity::Warning,
                "Checks for java.util.Vector usage.",
            ),
            || {
                RuleInstanceImpl::Ast(Box::new(ObsoleteTypeRule {
                    type_name: "Vector",
                    replacement: "ArrayList or Collections.synchronizedList()",
                }))
            },
        ),
        descriptor(
            RuleMeta::new(
                "CouldBeSwitchStatement",
                "org.codenarc.rule.convention.CouldBeSwitchStatementRule",
                Category::Convention,
                Severity::Warning,
                "If/else-if chains comparing one value can be a switch.",
            ),
            || RuleInstanceImpl::File(Box::new(CouldBeSwitchStatementRule)),
        ),
        descriptor(
            RuleMeta::new(
                "IfStatementCouldBeTernary",
                "org.codenarc.rule.convention.IfStatementCouldBeTernaryRule",
                Category::Convention,
                Severity::Warning,
                "If statements returning values can be ternaries.",
            ),
            || RuleInstanceImpl::Ast(Box::new(IfStatementCouldBeTernaryRule)),
        ),
        descriptor(
            RuleMeta::new(
                "PublicMethodsBeforeNonPublicMethods",
                "org.codenarc.rule.convention.PublicMethodsBeforeNonPublicMethodsRule",
                Category::Convention,
                Severity::Info,
                "Public methods should appear before non-public methods.",
            ),
            || RuleInstanceImpl::File(Box::new(PublicMethodsBeforeNonPublicMethodsRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "StaticFieldsBeforeInstanceFields",
                "org.codenarc.rule.convention.StaticFieldsBeforeInstanceFieldsRule",
                Category::Convention,
                Severity::Info,
                "Static fields should appear before instance fields.",
            ),
            || RuleInstanceImpl::File(Box::new(StaticFieldsBeforeInstanceFieldsRule)),
        ),
        descriptor(
            RuleMeta::new(
                "StaticMethodsBeforeInstanceMethods",
                "org.codenarc.rule.convention.StaticMethodsBeforeInstanceMethodsRule",
                Category::Convention,
                Severity::Info,
                "Static methods should appear before instance methods.",
            ),
            || RuleInstanceImpl::File(Box::new(StaticMethodsBeforeInstanceMethodsRule::default())),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{WildcardList, wildcard_match};

    #[test]
    fn wildcard_matching_handles_prefix_suffix_and_infix() {
        assert!(wildcard_match("id", "id"));
        assert!(!wildcard_match("id", "id2"));
        assert!(wildcard_match("*Id", "policyId"));
        assert!(!wildcard_match("*Id", "policyId2"));
        assert!(wildcard_match("get*By*", "getPolicyById"));
        assert!(wildcard_match("*", "anything"));
    }

    #[test]
    fn wildcard_list_parses_several_patterns() {
        let list = WildcardList::new("id, *Lock, temp");
        assert!(list.matches("id"));
        assert!(list.matches("writeLock"));
        assert!(!list.matches("name"));
        assert!(!WildcardList::new("").matches("name"));
    }
}
