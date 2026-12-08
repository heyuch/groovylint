//! Rules about methods that add no behaviour of their own.

use std::collections::BTreeMap;

use groovylint_core::Severity;
use groovylint_syntax::ast::{ClassDecl, ClassKind, Expr, ExprKind, Item, MethodDecl, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    Category, DiagnosticSink, FileContext, FileRule, Rule, RuleMeta, RuleProperties,
};

/// Reports a service method whose whole body is "validate, then delegate to one
/// repository query".
///
/// The method adds no behaviour: callers can call the repository directly. The
/// check is deliberately conservative — one `return` of a query call on a field
/// whose declared type ends with `Repository`, preceded only by assertion calls.
///
/// **Deprecated.** The general form is the architecture `notDelegatesTo`
/// constraint (0.3.0), which selects methods with the target language and matches
/// the delegate by type. This rule is kept for compatibility and may be removed
/// in 0.4; its defaults (`*Service`, `*Repository`, `SysParamAssert`) are the
/// reference project's conventions, not a general model. See ROADMAP §7.7.
pub struct RepositoryDelegationRule {
    class_suffixes: Vec<String>,
    repository_suffixes: Vec<String>,
    guard_classes: Vec<String>,
    query_prefixes: Vec<String>,
}

impl Default for RepositoryDelegationRule {
    fn default() -> Self {
        Self {
            class_suffixes: vec!["Service".to_string(), "ServiceImpl".to_string()],
            repository_suffixes: vec!["Repository".to_string()],
            guard_classes: vec!["SysParamAssert".to_string(), "ParamAssert".to_string()],
            query_prefixes: vec![
                "load".to_string(),
                "get".to_string(),
                "find".to_string(),
                "query".to_string(),
                "count".to_string(),
                "exists".to_string(),
                "has".to_string(),
                "select".to_string(),
                "search".to_string(),
            ],
        }
    }
}

impl Rule for RepositoryDelegationRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        if let Some(value) = properties.get("classSuffixes") {
            self.class_suffixes = parse_list(value, "classSuffixes")?;
        }
        if let Some(value) = properties.get("repositorySuffixes") {
            self.repository_suffixes = parse_list(value, "repositorySuffixes")?;
        }
        if let Some(value) = properties.get("guardClasses") {
            self.guard_classes = parse_list(value, "guardClasses")?;
        }
        if let Some(value) = properties.get("queryPrefixes") {
            self.query_prefixes = parse_list(value, "queryPrefixes")?;
        }
        Ok(())
    }
}

fn parse_list(value: &str, property: &str) -> Result<Vec<String>, String> {
    let entries: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect();
    if entries.is_empty() {
        return Err(format!("property `{property}` must not be empty"));
    }
    Ok(entries)
}

impl FileRule for RepositoryDelegationRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            if let Item::Class(class) = item {
                self.check_class(class, sink);
            }
        }
    }
}

impl RepositoryDelegationRule {
    fn check_class(&self, class: &ClassDecl, sink: &mut DiagnosticSink<'_>) {
        if class.kind != ClassKind::Class {
            return;
        }
        if !self
            .class_suffixes
            .iter()
            .any(|suffix| class.name.ends_with(suffix))
        {
            return;
        }
        let fields = field_types(class);
        for member in &class.members {
            let Item::Method(method) = member else {
                continue;
            };
            if method.body.is_none()
                || method.is_static
                || method.is_abstract
                || method.annotations.iter().any(|name| name == "Override")
            {
                continue;
            }
            let Some(delegation) = self.delegation(method, &fields) else {
                continue;
            };
            sink.report(
                method.span,
                format!(
                    "Method '{}' only delegates to {}.{}(); the repository can be called directly and this wrapper removed.",
                    method.name, delegation.field, delegation.method
                ),
            );
        }
    }

    fn delegation(
        &self,
        method: &MethodDecl,
        fields: &BTreeMap<String, String>,
    ) -> Option<Delegation> {
        let body = method.body.as_ref()?;
        let mut return_value = None;
        for (index, statement) in body.statements.iter().enumerate() {
            let last = index + 1 == body.statements.len();
            match statement {
                Stmt::Empty(_) => {}
                Stmt::Expr(expr) if is_guard(expr, &self.guard_classes) => {}
                Stmt::Return(returned) if last => return_value = returned.value.as_ref(),
                _ => return None,
            }
        }
        let call = return_value?;
        let ExprKind::Call {
            receiver: Some(receiver),
            name,
            ..
        } = &call.kind
        else {
            return None;
        };
        let field = field_name(receiver)?;
        let field_type = fields.get(field)?;
        if !self
            .repository_suffixes
            .iter()
            .any(|suffix| field_type.ends_with(suffix))
        {
            return None;
        }
        if !self
            .query_prefixes
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            return None;
        }
        Some(Delegation {
            field: field.to_string(),
            method: name.clone(),
        })
    }
}

struct Delegation {
    field: String,
    method: String,
}

fn field_types(class: &ClassDecl) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    for member in &class.members {
        if let Item::Field(field) = member
            && let Some(written) = &field.type_name
        {
            fields.insert(field.name.clone(), simple_type(written));
        }
    }
    fields
}

fn simple_type(written: &str) -> String {
    let name = groovylint_semantics::strip_generics(written);
    name.rsplit('.').next().unwrap_or(&name).to_string()
}

fn is_guard(expr: &Expr, guards: &[String]) -> bool {
    let ExprKind::Call {
        receiver: Some(receiver),
        ..
    } = &expr.kind
    else {
        return false;
    };
    let Some(name) = field_name(receiver) else {
        return false;
    };
    guards.iter().any(|guard| guard == name)
}

/// The field a call's receiver names: `repository`, `this.repository`.
fn field_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Variable(name) => Some(name),
        ExprKind::Property {
            receiver: inner,
            name,
            ..
        } if matches!(inner.kind, ExprKind::This) => Some(name),
        _ => None,
    }
}

/// Descriptors for delegation rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![descriptor(
        RuleMeta::new(
            "RepositoryDelegation",
            "groovylint.rule.RepositoryDelegationRule",
            Category::Design,
            Severity::Warning,
            "Deprecated: reports service methods that only validate and delegate to one repository query; use the architecture notDelegatesTo constraint.",
        ),
        || RuleInstanceImpl::File(Box::new(RepositoryDelegationRule::default())),
    )]
}
