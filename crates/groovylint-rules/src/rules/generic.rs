//! `CodeNarc` generic rules. Every rule in this module is driven by properties,
//! so it does nothing until the ruleset configures it.

use groovylint_core::Severity;
use groovylint_syntax::ast::{ExprKind, Item, Stmt};

use crate::registry::{RuleDescriptor, RuleInstanceImpl, descriptor};
use crate::rule::{
    Category, DiagnosticSink, FileContext, FileRule, Rule, RuleMeta, RuleProperties,
};

fn names_property(properties: &RuleProperties, name: &str) -> Vec<String> {
    let Some(value) = properties.get(name) else {
        return Vec::new();
    };
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn modifier_sets(properties: &RuleProperties, name: &str) -> Vec<Vec<String>> {
    names_property(properties, name)
        .into_iter()
        .map(|entry| entry.split_whitespace().map(ToString::to_string).collect())
        .filter(|set: &Vec<String>| !set.is_empty())
        .collect()
}

fn simple_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// Rejects a configured substring.
#[derive(Default)]
pub struct IllegalStringRule {
    needle: String,
}

impl Rule for IllegalStringRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.needle = properties.get("string").cloned().unwrap_or_default();
        Ok(())
    }
}

impl FileRule for IllegalStringRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        if self.needle.is_empty() {
            return;
        }
        let text = context.source.text().to_string();
        let mut offset = 0;
        while let Some(index) = text[offset..].find(&self.needle) {
            let start = offset + index;
            let line = context.source.line_col(start).line;
            if let Some(span) = context.source.line_span(line) {
                sink.report(span, format!("Found illegal string: {}", self.needle));
            }
            offset = start + self.needle.len();
        }
    }
}

/// Rejects a configured regular expression.
#[derive(Default)]
pub struct IllegalRegexRule {
    pattern: Option<regex::Regex>,
}

impl Rule for IllegalRegexRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let Some(value) = properties.get("regex") else {
            self.pattern = None;
            return Ok(());
        };
        self.pattern = Some(
            regex::Regex::new(value).map_err(|error| format!("invalid regex property: {error}"))?,
        );
        Ok(())
    }
}

impl FileRule for IllegalRegexRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let Some(pattern) = &self.pattern else {
            return;
        };
        let text = context.source.text();
        for matched in pattern.find_iter(text) {
            let line = context.source.line_col(matched.start()).line;
            let Some(span) = context.source.line_span(line) else {
                continue;
            };
            sink.report(
                span,
                format!("Found illegal regex match: {}", matched.as_str()),
            );
        }
    }
}

/// Requires a configured substring.
#[derive(Default)]
pub struct RequiredStringRule {
    needle: String,
}

impl Rule for RequiredStringRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.needle = properties.get("string").cloned().unwrap_or_default();
        Ok(())
    }
}

impl FileRule for RequiredStringRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        if self.needle.is_empty() || context.source.text().contains(&self.needle) {
            return;
        }
        let Some(span) = context.source.line_span(1) else {
            return;
        };
        sink.report(span, format!("Missing required string: {}", self.needle));
    }
}

/// Requires a configured regular expression.
#[derive(Default)]
pub struct RequiredRegexRule {
    pattern: Option<regex::Regex>,
}

impl Rule for RequiredRegexRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        let Some(value) = properties.get("regex") else {
            self.pattern = None;
            return Ok(());
        };
        self.pattern = Some(
            regex::Regex::new(value).map_err(|error| format!("invalid regex property: {error}"))?,
        );
        Ok(())
    }
}

impl FileRule for RequiredRegexRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        let Some(pattern) = &self.pattern else {
            return;
        };
        if pattern.is_match(context.source.text()) {
            return;
        }
        let Some(span) = context.source.line_span(1) else {
            return;
        };
        sink.report(span, "Missing required regex match");
    }
}

/// Rejects imports and allocations of configured class names.
#[derive(Default)]
pub struct IllegalClassReferenceRule {
    class_names: Vec<String>,
}

impl Rule for IllegalClassReferenceRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.class_names = names_property(properties, "classNames");
        Ok(())
    }
}

impl FileRule for IllegalClassReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for import in &context.script.imports {
            let imported = simple_name(&import.path);
            if !self.class_names.iter().any(|name| name == imported) {
                continue;
            }
            sink.report(
                import.span,
                format!("Found illegal class reference {imported}"),
            );
        }
    }
}

/// Rejects imports of configured packages.
#[derive(Default)]
pub struct IllegalPackageReferenceRule {
    package_names: Vec<String>,
}

impl Rule for IllegalPackageReferenceRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.package_names = names_property(properties, "packageNames");
        Ok(())
    }
}

impl FileRule for IllegalPackageReferenceRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        if self.package_names.is_empty() {
            return;
        }
        // The import line is a reference too, and CodeNarc reports it as such.
        for import in &context.script.imports {
            let package = if import.is_static {
                let trimmed = import.path.trim_end_matches('*').trim_end_matches('.');
                trimmed
                    .rsplit_once('.')
                    .map_or(trimmed, |(package, _)| package)
            } else {
                crate::rules::types::import_package(&import.path)
            };
            for pattern in &self.package_names {
                if !crate::rules::types::wildcard_matches(package, pattern.trim()) {
                    continue;
                }
                sink.report(
                    import.span,
                    format!("Found reference to illegal package name {package}"),
                );
                break;
            }
        }
        // CodeNarc looks at every type reference, not only at imports: a fully
        // qualified field type is just as much a reference to the package.
        for reference in crate::rules::types::type_references(context.script) {
            for package in &self.package_names {
                if !crate::rules::types::package_matches(&reference.name, package) {
                    continue;
                }
                sink.report(
                    reference.span,
                    format!("Found illegal package reference {package}"),
                );
                break;
            }
        }
    }
}

/// Rejects subclasses of configured superclasses.
#[derive(Default)]
pub struct IllegalSubclassRule {
    superclass_names: Vec<String>,
}

impl Rule for IllegalSubclassRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.superclass_names = names_property(properties, "superclassNames");
        Ok(())
    }
}

impl FileRule for IllegalSubclassRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            let Item::Class(class) = item else {
                continue;
            };
            let Some(parent) = &class.extends else {
                continue;
            };
            if !self
                .superclass_names
                .iter()
                .any(|name| simple_name(parent) == name)
            {
                continue;
            }
            sink.report(
                class.span,
                format!(
                    "The class {} extends the illegal superclass {parent}",
                    class.name
                ),
            );
        }
    }
}

/// Rejects fields on classes that should stay stateless.
#[derive(Default)]
pub struct StatelessClassRule {
    apply_class_names: Vec<String>,
    apply_file_names: Vec<String>,
    apply_files_matching: bool,
    ignored_names: Vec<String>,
    ignored_types: Vec<String>,
}

impl Rule for StatelessClassRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.apply_class_names = names_property(properties, "applyToClassNames");
        self.apply_file_names = names_property(properties, "applyToFileNames");
        self.apply_files_matching = properties.get("applyToFilesMatching").is_some();
        self.ignored_names = names_property(properties, "ignoreFieldNames");
        self.ignored_names
            .extend(names_property(properties, "addToIgnoreFieldNames"));
        self.ignored_types = names_property(properties, "ignoreFieldTypes");
        Ok(())
    }
}

impl StatelessClassRule {
    fn applies_to(
        &self,
        context: &FileContext<'_>,
        class: &groovylint_syntax::ast::ClassDecl,
    ) -> bool {
        if self.apply_class_names.is_empty()
            && self.apply_file_names.is_empty()
            && !self.apply_files_matching
        {
            return false;
        }
        if self
            .apply_class_names
            .iter()
            .any(|pattern| wildcard_matches(pattern, &class.name))
        {
            return true;
        }
        let file_name = context
            .source
            .path()
            .to_string_lossy()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        self.apply_file_names
            .iter()
            .any(|pattern| wildcard_matches(pattern, &file_name))
            || self.apply_files_matching
    }

    fn ignored_field(&self, field: &groovylint_syntax::ast::FieldDecl) -> bool {
        field.is_final
            || has_any_annotation(&field.annotations, &["Inject", "Value"])
            || self
                .ignored_names
                .iter()
                .any(|pattern| wildcard_matches(pattern, &field.name))
            || self.ignored_types.iter().any(|pattern| {
                wildcard_matches(
                    pattern,
                    field.type_name.as_deref().unwrap_or("java.lang.Object"),
                )
            })
    }
}

fn has_any_annotation(annotations: &[String], names: &[&str]) -> bool {
    annotations.iter().any(|annotation| {
        let simple = simple_name(annotation);
        names.contains(&simple)
    })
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

impl FileRule for StatelessClassRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            let Item::Class(class) = item else {
                continue;
            };
            if !self.applies_to(context, class)
                || has_any_annotation(&class.annotations, &["Immutable"])
            {
                continue;
            }
            for member in &class.members {
                let Item::Field(field) = member else {
                    continue;
                };
                if self.ignored_field(field) {
                    continue;
                }
                sink.report(
                    field.span,
                    format!(
                        "The class {} should be stateless but declares a field",
                        class.name
                    ),
                );
            }
        }
    }
}

/// Checks member modifiers against configured allowed or illegal sets.
#[derive(Default)]
pub struct IllegalClassMemberRule {
    illegal_field: Vec<Vec<String>>,
    allowed_field: Vec<Vec<String>>,
    illegal_method: Vec<Vec<String>>,
    allowed_method: Vec<Vec<String>>,
    illegal_property: Vec<Vec<String>>,
    allowed_property: Vec<Vec<String>>,
    ignore_method_names: Vec<String>,
    ignore_method_annotations: Vec<String>,
}

impl Rule for IllegalClassMemberRule {
    fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        self.illegal_field = modifier_sets(properties, "illegalFieldModifiers");
        self.allowed_field = modifier_sets(properties, "allowedFieldModifiers");
        self.illegal_method = modifier_sets(properties, "illegalMethodModifiers");
        self.allowed_method = modifier_sets(properties, "allowedMethodModifiers");
        self.illegal_property = modifier_sets(properties, "illegalPropertyModifiers");
        self.allowed_property = modifier_sets(properties, "allowedPropertyModifiers");
        self.ignore_method_names = names_property(properties, "ignoreMethodNames");
        self.ignore_method_annotations =
            names_property(properties, "ignoreMethodsWithAnnotationNames");
        Ok(())
    }
}

fn field_modifiers(field: &groovylint_syntax::ast::FieldDecl) -> Vec<&'static str> {
    let mut modifiers = Vec::new();
    if field.is_public {
        modifiers.push("public");
    }
    if field.is_private {
        modifiers.push("private");
    }
    if field.is_protected {
        modifiers.push("protected");
    }
    if field.is_static {
        modifiers.push("static");
    }
    if field.is_final {
        modifiers.push("final");
    }
    if field.is_transient {
        modifiers.push("transient");
    }
    if field.is_volatile {
        modifiers.push("volatile");
    }
    modifiers
}

fn method_modifiers(method: &groovylint_syntax::ast::MethodDecl) -> Vec<&'static str> {
    let mut modifiers = Vec::new();
    if method.is_public {
        modifiers.push("public");
    }
    if method.is_private {
        modifiers.push("private");
    }
    if method.is_protected {
        modifiers.push("protected");
    }
    if method.is_static {
        modifiers.push("static");
    }
    if method.is_final {
        modifiers.push("final");
    }
    if method.is_abstract {
        modifiers.push("abstract");
    }
    if method.is_synchronized {
        modifiers.push("synchronized");
    }
    modifiers
}

fn matches_any(modifiers: &[&str], configured: &[Vec<String>]) -> bool {
    configured.iter().any(|set| {
        set.iter()
            .all(|wanted| modifiers.contains(&wanted.as_str()))
    })
}

impl IllegalClassMemberRule {
    fn check_field(
        &self,
        name: &str,
        modifiers: &[&str],
        is_property: bool,
        span: groovylint_core::Span,
        sink: &mut DiagnosticSink<'_>,
    ) {
        let (illegal, allowed) = if is_property
            && (!self.illegal_property.is_empty() || !self.allowed_property.is_empty())
        {
            (&self.illegal_property, &self.allowed_property)
        } else {
            (&self.illegal_field, &self.allowed_field)
        };
        if matches_any(modifiers, illegal) {
            let kind = if is_property { "property" } else { "field" };
            sink.report(span, format!("{kind} \"{name}\" has an illegal modifier"));
        } else if !allowed.is_empty() && !matches_any(modifiers, allowed) {
            let kind = if is_property { "property" } else { "field" };
            sink.report(
                span,
                format!("{kind} \"{name}\" does not have an allowed modifier"),
            );
        }
    }
}

impl FileRule for IllegalClassMemberRule {
    fn check(&mut self, context: &FileContext<'_>, sink: &mut DiagnosticSink<'_>) {
        for item in &context.script.items {
            let Item::Class(class) = item else {
                continue;
            };
            for member in &class.members {
                match member {
                    Item::Field(field) => {
                        let modifiers = field_modifiers(field);
                        let is_property =
                            !field.is_public && !field.is_private && !field.is_protected;
                        self.check_field(&field.name, &modifiers, is_property, field.span, sink);
                    }
                    Item::Statement(statement) => {
                        let (name, span) = match statement {
                            Stmt::Expr(expr) => {
                                let ExprKind::Variable(name) = &expr.kind else {
                                    continue;
                                };
                                (name.as_str(), expr.span)
                            }
                            Stmt::VarDecl(decl) => (decl.name.as_str(), decl.span),
                            _ => continue,
                        };
                        let line = context.source.line_col(span.start).line;
                        let text = context.source.line_text(line).unwrap_or_default();
                        let Some(position) = text.find(name) else {
                            continue;
                        };
                        let words: Vec<&str> = text
                            .get(..position)
                            .unwrap_or_default()
                            .split_whitespace()
                            .filter(|word| {
                                matches!(
                                    *word,
                                    "public"
                                        | "private"
                                        | "protected"
                                        | "static"
                                        | "final"
                                        | "transient"
                                        | "volatile"
                                )
                            })
                            .collect();
                        let is_property = !words
                            .iter()
                            .any(|word| matches!(*word, "public" | "private" | "protected"));
                        self.check_field(name, &words, is_property, span, sink);
                    }
                    Item::Method(method) => {
                        if self
                            .ignore_method_names
                            .iter()
                            .any(|pattern| wildcard_matches(pattern, &method.name))
                            || self.ignore_method_annotations.iter().any(|pattern| {
                                method
                                    .annotations
                                    .iter()
                                    .any(|annotation| wildcard_matches(pattern, annotation))
                            })
                        {
                            continue;
                        }
                        let modifiers = method_modifiers(method);
                        if matches_any(&modifiers, &self.illegal_method) {
                            sink.report(
                                method.span,
                                format!("Method \"{}\" has an illegal modifier", method.name),
                            );
                        } else if !self.allowed_method.is_empty()
                            && !matches_any(&modifiers, &self.allowed_method)
                        {
                            sink.report(
                                method.span,
                                format!(
                                    "Method \"{}\" does not have an allowed modifier",
                                    method.name
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Descriptors for generic rules.
#[must_use]
pub fn descriptors() -> Vec<RuleDescriptor> {
    vec![
        descriptor(
            RuleMeta::new(
                "IllegalString",
                "org.codenarc.rule.generic.IllegalStringRule",
                Category::Generic,
                Severity::Warning,
                "Checks for a configured illegal string.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalStringRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "IllegalRegex",
                "org.codenarc.rule.generic.IllegalRegexRule",
                Category::Generic,
                Severity::Warning,
                "Checks for a configured illegal regex.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalRegexRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "RequiredString",
                "org.codenarc.rule.generic.RequiredStringRule",
                Category::Generic,
                Severity::Warning,
                "Checks for a configured required string.",
            ),
            || RuleInstanceImpl::File(Box::new(RequiredStringRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "RequiredRegex",
                "org.codenarc.rule.generic.RequiredRegexRule",
                Category::Generic,
                Severity::Warning,
                "Checks for a configured required regex.",
            ),
            || RuleInstanceImpl::File(Box::new(RequiredRegexRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "IllegalClassReference",
                "org.codenarc.rule.generic.IllegalClassReferenceRule",
                Category::Generic,
                Severity::Warning,
                "Checks for references to configured class names.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalClassReferenceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "IllegalPackageReference",
                "org.codenarc.rule.generic.IllegalPackageReferenceRule",
                Category::Generic,
                Severity::Warning,
                "Checks for references to configured packages.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalPackageReferenceRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "IllegalSubclass",
                "org.codenarc.rule.generic.IllegalSubclassRule",
                Category::Generic,
                Severity::Warning,
                "Checks for subclasses of configured superclasses.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalSubclassRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "StatelessClass",
                "org.codenarc.rule.generic.StatelessClassRule",
                Category::Generic,
                Severity::Warning,
                "Checks that configured classes declare no state.",
            ),
            || RuleInstanceImpl::File(Box::new(StatelessClassRule::default())),
        ),
        descriptor(
            RuleMeta::new(
                "IllegalClassMember",
                "org.codenarc.rule.generic.IllegalClassMemberRule",
                Category::Generic,
                Severity::Warning,
                "Checks member modifiers against configured sets.",
            ),
            || RuleInstanceImpl::File(Box::new(IllegalClassMemberRule::default())),
        ),
    ]
}
