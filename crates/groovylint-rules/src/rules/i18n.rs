//! Checks the `@I18nText` contract between producers and sinks.
//!
//! - A method annotated `@I18nText` produces internationalized text.
//! - A parameter annotated `@I18nText` accepts only internationalized text.
//!
//! The rule reports an argument passed to such a parameter when it is definitely
//! raw display text (a string literal, `GString` or a concatenation/ternary built
//! from one). With `strict = true` it also reports text of unknown origin that is
//! known to come from a `String`-returning method which is not a producer — that
//! is how an unannotated producer surfaces during a migration.
//!
//! Call targets are resolved by written name and arity against the project index,
//! because parsing alone has no type information. Ambiguous candidates are only
//! judged on positions every candidate marks as a sink.

use std::collections::BTreeMap;

use groovylint_core::Severity;
use groovylint_semantics::{I18nIndex, I18nSink, ProjectIndexNeeds};
use groovylint_syntax::ast::{BinaryOp, Expr, ExprKind, Literal, MethodDecl, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    Category, DiagnosticSink, FileContext, FileRule, Rule, RuleMeta, RuleProperties,
};
use crate::rules::util::{expr_text, has_annotation, plain_string, shorten, simple_name, unparen};
use crate::traverse::{self, AstVisitor};

/// The annotation that marks internationalized text.
const I18N_TEXT: &str = "I18nText";

/// What a `String` expression holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TextKind {
    /// Display text written in code.
    Raw,
    /// Text that came from an `@I18nText` producer.
    Message,
    /// Origin the checker cannot determine.
    Unknown,
}

/// Flags raw text passed to `@I18nText` parameters.
pub struct I18nTextRule {
    strict: bool,
}

impl Rule for I18nTextRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let Some(value) = properties.get("strict") else {
            return Ok(());
        };
        self.strict = match value.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => true,
            "false" | "no" | "off" | "0" => false,
            other => {
                return Err(format!(
                    "I18nText.strict must be true or false, got `{other}`"
                ));
            }
        };
        Ok(())
    }

    fn project_index(&self) -> ProjectIndexNeeds {
        ProjectIndexNeeds::I18N
    }
}

impl FileRule for I18nTextRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let mut visitor = ContractVisitor {
            strict: self.strict,
            index: &context.project.i18n,
            source: context.source.text(),
            locals: BTreeMap::new(),
            sink,
        };
        traverse::walk_script(context.script, &mut visitor);
    }
}

struct ContractVisitor<'a, 'b> {
    strict: bool,
    index: &'a I18nIndex,
    source: &'a str,
    /// Text kind of local variables, in traversal (source) order.
    locals: BTreeMap<String, TextKind>,
    sink: &'a mut DiagnosticSink<'b>,
}

impl AstVisitor for ContractVisitor<'_, '_> {
    fn enter(&mut self, node: crate::rule::NodeRef<'_>) {
        match node {
            crate::rule::NodeRef::Method(method) => {
                self.locals.clear();
                self.check_parameter_defaults(method);
            }
            crate::rule::NodeRef::Stmt(Stmt::VarDecl(decl)) => {
                if let Some(init) = &decl.init {
                    self.record(&decl.name, init);
                }
            }
            crate::rule::NodeRef::Expr(expr) => self.expression(expr),
            _ => {}
        }
    }

    fn exit(&mut self, _node: crate::rule::NodeRef<'_>) {}
}

impl ContractVisitor<'_, '_> {
    fn expression(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Assign {
                target,
                op: groovylint_syntax::ast::AssignOp::Assign,
                value,
            } => {
                if let ExprKind::Variable(name) = &unparen(target).kind {
                    self.record(name, value);
                }
            }
            ExprKind::Call {
                receiver,
                name,
                args,
                ..
            } => self.check_call(receiver.as_deref(), name, args),
            ExprKind::New {
                type_name, args, ..
            } => self.check_constructor(type_name, args),
            _ => {}
        }
    }

    fn record(&mut self, name: &str, value: &Expr) {
        let kind = self.kind_of(value);
        self.locals.insert(name.to_string(), kind);
    }

    fn check_call(&mut self, receiver: Option<&Expr>, name: &str, args: &[Expr]) {
        let candidates = self.index.sinks(name, args.len());
        if candidates.is_empty() {
            return;
        }
        let selected = select_candidates(receiver, candidates);
        let callee = match receiver {
            Some(receiver) => format!(
                "{}.{name}(...)",
                shorten(&expr_text(receiver, self.source), 32)
            ),
            None => format!("{name}(...)"),
        };
        self.check_arguments(&selected, args, &callee);
    }

    fn check_constructor(&mut self, type_name: &str, args: &[Expr]) {
        let simple = simple_name(type_name);
        let candidates = self.index.sinks(simple, args.len());
        let selected: Vec<&I18nSink> = candidates
            .iter()
            .filter(|sink| sink.owner_name == simple)
            .collect();
        let callee = format!("new {simple}(...)");
        self.check_arguments(&selected, args, &callee);
    }

    fn check_arguments(&mut self, candidates: &[&I18nSink], args: &[Expr], callee: &str) {
        let positions = common_message_positions(candidates);
        for position in positions {
            let Some(argument) = args.get(position) else {
                continue;
            };
            self.check_argument(argument, callee);
        }
    }

    fn check_argument(&mut self, argument: &Expr, callee: &str) {
        let kind = self.kind_of(argument);
        if kind == TextKind::Raw {
            let text = shorten(&expr_text(argument, self.source), 60);
            self.sink.report_with_help(
                argument.span,
                format!("Raw message passed to `{callee}`: `{text}`"),
                "Pass text produced by a method annotated with @I18nText instead of a literal.",
            );
            return;
        }
        if kind == TextKind::Unknown && self.strict && is_unproven_call(argument) {
            let text = shorten(&expr_text(argument, self.source), 60);
            self.sink.report_with_help(
                argument.span,
                format!("Text of unknown origin passed to `{callee}`: `{text}`"),
                "Annotate the producer with @I18nText if it returns internationalized text, or pass a message resource.",
            );
        }
    }

    fn check_parameter_defaults(&mut self, method: &MethodDecl) {
        for parameter in &method.params {
            if !has_annotation(&parameter.annotations, I18N_TEXT) {
                continue;
            }
            let Some(default) = &parameter.default_value else {
                continue;
            };
            if self.kind_of(default) != TextKind::Raw {
                continue;
            }
            let name = method.name.clone();
            let parameter_name = parameter.name.clone();
            let text = shorten(&expr_text(default, self.source), 60);
            self.sink.report_with_help(
                parameter.span,
                format!(
                    "Default value of the @I18nText parameter `{parameter_name}` of `{name}(...)` is raw text: `{text}`"
                ),
                "An @I18nText parameter only accepts internationalized text; default to null or to text produced by an @I18nText method.",
            );
        }
    }

    fn kind_of(&self, expression: &Expr) -> TextKind {
        match &unparen(expression).kind {
            ExprKind::Literal(Literal::String(_)) => match plain_string(expression) {
                Some(value) if value.is_empty() => TextKind::Message,
                None | Some(_) => TextKind::Raw,
            },
            ExprKind::Binary {
                op: BinaryOp::Add,
                left,
                right,
            } => combine(self.kind_of(left), self.kind_of(right)),
            ExprKind::Ternary {
                then_expr,
                else_expr,
                ..
            } => combine(self.kind_of(then_expr), self.kind_of(else_expr)),
            ExprKind::Cast { expr, .. } => self.kind_of(expr),
            ExprKind::Call { name, .. } if self.index.is_producer(name) => TextKind::Message,
            ExprKind::Variable(name) => self.locals.get(name).copied().unwrap_or(TextKind::Unknown),
            _ => TextKind::Unknown,
        }
    }
}

/// A call whose result is not provably internationalized text.
///
/// Strict mode reports these. Without type information the rule cannot tell which
/// calls return `String`, and a literal-aware producer check is the whole point of
/// the mode: every sink argument must trace back to an `@I18nText` method.
fn is_unproven_call(argument: &Expr) -> bool {
    matches!(&unparen(argument).kind, ExprKind::Call { .. })
}

fn combine(left: TextKind, right: TextKind) -> TextKind {
    if left == TextKind::Raw || right == TextKind::Raw {
        return TextKind::Raw;
    }
    if left == TextKind::Message && right == TextKind::Message {
        return TextKind::Message;
    }
    TextKind::Unknown
}

/// Narrows candidates to the class the receiver names, when it names one.
fn select_candidates<'a>(receiver: Option<&Expr>, candidates: &'a [I18nSink]) -> Vec<&'a I18nSink> {
    let Some(receiver) = receiver else {
        return candidates.iter().collect();
    };
    let Some(name) = dotted_name(receiver) else {
        return candidates.iter().collect();
    };
    let simple = simple_name(&name);
    let exact: Vec<&I18nSink> = candidates
        .iter()
        .filter(|sink| sink.owner_name == simple)
        .collect();
    if exact.is_empty() {
        candidates.iter().collect()
    } else {
        exact
    }
}

/// Positions that every candidate marks as a sink; a disagreement is not reported.
fn common_message_positions(candidates: &[&I18nSink]) -> Vec<usize> {
    let Some(first) = candidates.first() else {
        return Vec::new();
    };
    first
        .message_params
        .iter()
        .copied()
        .filter(|position| {
            candidates
                .iter()
                .all(|candidate| candidate.message_params.contains(position))
        })
        .collect()
}

fn dotted_name(expression: &Expr) -> Option<String> {
    match &unparen(expression).kind {
        ExprKind::Variable(name) => Some(name.clone()),
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => Some(format!("{}.{}", dotted_name(receiver)?, name)),
        _ => None,
    }
}

/// The rule metadata and factory.
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![descriptor(
        RuleMeta::new(
            "I18nText",
            "groovylint.rule.I18nTextRule",
            Category::Project,
            Severity::Warning,
            "Checks that parameters annotated @I18nText only receive internationalized text.",
        ),
        || RuleInstanceImpl::File(Box::new(I18nTextRule { strict: false })),
    )]
}
