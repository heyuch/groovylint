//! Compact per-file facts shared by the rule engine and the architecture engine.

use std::path::{Path, PathBuf};

use groovylint_core::Span;
use groovylint_syntax::ast::{
    Annotation, AssignOp, BinaryOp, Block, ClassDecl, ClassKind as AstClassKind, Expr, ExprKind,
    Item, Literal, MethodDecl, Script, Stmt,
};
use serde::{Deserialize, Serialize};

/// Identity of a class declaration in the project.
///
/// A bare FQN is not unique: the same class name can exist in two modules (and
/// in generated/source overlap). The module is part of the identity.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ClassId {
    pub module: String,
    pub fqn: String,
}

impl ClassId {
    #[must_use]
    pub fn new(module: impl Into<String>, fqn: impl Into<String>) -> Self {
        Self {
            module: module.into(),
            fqn: fqn.into(),
        }
    }

    /// Canonical key used when an FQN is ambiguous across modules.
    #[must_use]
    pub fn node_key(&self) -> String {
        format!("{}::{}", self.module, self.fqn)
    }

    /// Parses the key produced by [`ClassId::node_key`].
    #[must_use]
    pub fn from_node_key(key: &str) -> Option<Self> {
        let (module, fqn) = key.split_once("::")?;
        Some(Self::new(module, fqn))
    }
}

/// Identity of a method declaration, including written parameter types.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct MethodId {
    pub class: ClassId,
    pub name: String,
    pub parameter_types: Vec<String>,
}

/// Identity of a field declaration.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct FieldId {
    pub class: ClassId,
    pub name: String,
}

/// Which fact categories an analysis needs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FactPlan(u16);

impl FactPlan {
    pub const IMPORTS: Self = Self(1 << 0);
    pub const CLASSES: Self = Self(1 << 1);
    pub const METHODS: Self = Self(1 << 2);
    pub const FIELDS: Self = Self(1 << 3);
    pub const ANNOTATIONS: Self = Self(1 << 4);
    pub const TYPE_REFS: Self = Self(1 << 5);
    pub const PARAMS: Self = Self(1 << 6);
    pub const CONTAINERS: Self = Self(1 << 7);
    pub const LOCALS: Self = Self(1 << 8);

    /// Declaration facts needed to answer "what is this symbol?".
    pub const DECLARATIONS: Self = Self(
        Self::CLASSES.0 | Self::METHODS.0 | Self::FIELDS.0 | Self::ANNOTATIONS.0 | Self::PARAMS.0,
    );

    /// Full symbol pass: declarations plus imports for name resolution.
    pub const SYMBOLS: Self = Self(Self::IMPORTS.0 | Self::DECLARATIONS.0);

    /// Reference facts; this is the expensive, changed-only part.
    pub const REFERENCES: Self = Self::TYPE_REFS;

    #[must_use]
    pub const fn all() -> Self {
        Self(
            Self::IMPORTS.0
                | Self::CLASSES.0
                | Self::METHODS.0
                | Self::FIELDS.0
                | Self::ANNOTATIONS.0
                | Self::TYPE_REFS.0
                | Self::PARAMS.0
                | Self::CONTAINERS.0
                | Self::LOCALS.0,
        )
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// One import declaration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ImportFact {
    pub path: String,
    pub alias: Option<String>,
    pub is_static: bool,
    pub suppressed_rules: Vec<String>,
    pub span: Span,
}

/// One annotation on a declaration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AnnotationFact {
    /// The name as written, usually a simple name.
    pub name: String,
    /// The resolved fully qualified name, when the imports answer it.
    ///
    /// Configurations name annotations in full, so matching only the written name
    /// made every FQN in a config match nothing.
    pub qualified: Option<String>,
    pub raw_arguments: Option<String>,
}

impl AnnotationFact {
    fn from_ast(annotation: &Annotation) -> Self {
        Self {
            name: annotation.name.clone(),
            qualified: None,
            raw_arguments: annotation.raw_arguments.clone(),
        }
    }
}

/// A field declaration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FieldFact {
    pub owner: String,
    pub name: String,
    pub type_name: Option<String>,
    pub annotations: Vec<AnnotationFact>,
    pub modifiers: Vec<String>,
    /// A compact call shape for fields initialized by a method call.
    pub initializer: Option<InitializerFact>,
    /// The constructed type when the initializer is `new Type(...)`.
    pub initializer_type: Option<String>,
    pub span: Span,
}

/// A local declaration (including top-level script variables).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LocalFact {
    pub name: String,
    pub type_name: Option<String>,
    /// The constructed type when the initializer is `new Type(...)`.
    pub initializer_type: Option<String>,
    pub span: Span,
}

/// A field initializer call shape, e.g. `LoggerFactory.getLogger(Foo)`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct InitializerFact {
    pub receiver: Option<String>,
    pub name: String,
    pub arguments: Vec<InitializerArg>,
}

/// One argument of an initializer call.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum InitializerArg {
    /// A string literal, including its delimiters.
    String(String),
    /// A name or dotted property expression such as `Foo.class`.
    Name(String),
    /// Any expression the fact layer does not model.
    Other,
}

fn initializer_fact(expr: &Expr) -> Option<InitializerFact> {
    let ExprKind::Call {
        receiver,
        name,
        args,
        safe: false,
    } = &expr.kind
    else {
        return None;
    };
    Some(InitializerFact {
        receiver: receiver.as_deref().and_then(expr_name),
        name: name.clone(),
        arguments: args
            .iter()
            .map(|arg| match &arg.kind {
                ExprKind::Literal(Literal::String(value)) => InitializerArg::String(value.clone()),
                _ => expr_name(arg).map_or(InitializerArg::Other, InitializerArg::Name),
            })
            .collect(),
    })
}

fn expr_name(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Variable(name) => Some(name.clone()),
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => Some(format!("{}.{}", expr_name(receiver)?, name)),
        _ => None,
    }
}

/// The shape of one `return` expression, kept for rules that constrain what a method
/// may answer with rather than what it declares.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ReturnKind {
    /// `return null`
    Null,
    /// A literal other than null: a string, number, boolean or regex.
    Literal,
    /// A bare name: a field or local variable, resolved later.
    Identifier(String),
    /// `Owner.member`, the written form of a qualified constant.
    Member {
        /// Written receiver.
        owner: String,
        /// Member name.
        member: String,
    },
    /// Anything else: a call result, an expression, a collection literal.
    Other,
}

/// A method or constructor declaration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MethodFact {
    pub owner: String,
    pub name: String,
    pub return_type: Option<String>,
    /// Type arguments of the return type, flattened: `List<OrderDO>` gives `["OrderDO"]`.
    pub return_type_arguments: Vec<String>,
    /// Every `return` in the method's own body, in source order.
    pub returns: Vec<ReturnKind>,
    /// Normalized shape when the body only forwards to one collaborator.
    #[serde(default)]
    pub delegation: Option<DelegationFact>,
    pub annotations: Vec<AnnotationFact>,
    pub modifiers: Vec<String>,
    pub parameters: Vec<ParameterFact>,
    /// Written parameter types, used to distinguish overloads with the same arity.
    ///
    /// `def` parameters use `<untyped>`.
    pub parameter_types: Vec<String>,
    pub span: Span,
}

impl MethodFact {
    #[must_use]
    pub fn id(&self) -> String {
        format!(
            "{}#{}({})",
            self.owner,
            self.name,
            self.parameter_types.join(",")
        )
    }

    #[must_use]
    pub fn method_id(&self, module: &str) -> MethodId {
        MethodId {
            class: ClassId::new(module, self.owner.clone()),
            name: self.name.clone(),
            parameter_types: self.parameter_types.clone(),
        }
    }

    /// Signature without the owner FQN: `name(String,Integer)`.
    #[must_use]
    pub fn signature(&self) -> String {
        format!("{}({})", self.name, self.parameter_types.join(","))
    }

    /// Node key for a class identity (FQN for unique classes, key for ambiguous).
    #[must_use]
    pub fn id_for(&self, class_node: &str) -> String {
        format!("{class_node}#{}", self.signature())
    }
}

/// The shape of a method body that only forwards to one collaborator.
///
/// The fact is deliberately syntactic: `receiver` is the field (or parameter)
/// whose method is called, `leading_calls` are the receivers of the statements
/// before it (assertion helpers, normally), and `stored_in` is set when the
/// result is assigned to a local and returned unchanged.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DelegationFact {
    /// Field or parameter that receives the call.
    pub receiver: String,
    /// Called method.
    pub callee: String,
    /// Local that holds the result before the `return`, when used.
    pub stored_in: Option<String>,
    /// Receivers of the calls before the forwarding call.
    pub leading_calls: Vec<String>,
    /// Whether the forwarding call is a statement (void) instead of a return.
    pub is_void: bool,
}

/// One method parameter.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ParameterFact {
    pub name: String,
    pub type_name: Option<String>,
    pub annotations: Vec<AnnotationFact>,
}

/// A class-like declaration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ClassFact {
    pub fqn: String,
    pub name: String,
    pub package: Option<String>,
    pub module: String,
    pub kind: AstClassKind,
    pub is_abstract: bool,
    pub is_nested: bool,
    pub annotations: Vec<AnnotationFact>,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub methods: Vec<MethodFact>,
    pub fields: Vec<FieldFact>,
    pub span: Span,
}

impl ClassFact {
    #[must_use]
    pub fn id(&self) -> ClassId {
        ClassId::new(self.module.clone(), self.fqn.clone())
    }
}

/// A written type reference from a class.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReferenceFact {
    pub from: String,
    pub to: String,
    pub kind: ReferenceKind,
    pub span: Span,
}

/// Why a type name appeared in a class.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ReferenceKind {
    Extends,
    Implements,
    FieldType,
    ReturnType,
    ParamType,
    LocalType,
    New,
    Cast,
    Annotation,
    Import,
    ClassLiteral,
    InstanceOf,
    QualifiedName,
    CatchType,
    ClosureParam,
}

fn new_type(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::New { type_name, .. } => Some(type_name.clone()),
        ExprKind::Paren(inner) => new_type(inner),
        _ => None,
    }
}

fn dotted_name(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Variable(name) => Some(name.clone()),
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => Some(format!("{}.{}", dotted_name(receiver)?, name)),
        _ => None,
    }
}

/// Facts extracted from one file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileFacts {
    pub path: PathBuf,
    pub module: String,
    pub package: Option<String>,
    pub plan: FactPlan,
    pub imports: Vec<ImportFact>,
    pub classes: Vec<ClassFact>,
    pub references: Vec<ReferenceFact>,
    /// Local declarations, in traversal order.
    pub locals: Vec<LocalFact>,
    /// Source spans of list/map literals, for container-aware rules.
    pub collections: Vec<Span>,
}

/// Pure declaration facts for one file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FileSymbols {
    pub path: PathBuf,
    pub module: String,
    pub package: Option<String>,
    pub imports: Vec<ImportFact>,
    pub classes: Vec<ClassFact>,
}

/// Pure reference facts for one file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FileReferences {
    pub path: PathBuf,
    pub module: String,
    pub references: Vec<ReferenceFact>,
}

impl FileFacts {
    /// Projects the declaration part of this file.
    #[must_use]
    pub fn symbols(&self) -> FileSymbols {
        FileSymbols {
            path: self.path.clone(),
            module: self.module.clone(),
            package: self.package.clone(),
            imports: self.imports.clone(),
            classes: self.classes.clone(),
        }
    }

    /// Projects the reference part of this file.
    #[must_use]
    pub fn reference_facts(&self) -> FileReferences {
        FileReferences {
            path: self.path.clone(),
            module: self.module.clone(),
            references: self.references.clone(),
        }
    }
}

/// Event-driven fact collector used by the single AST traversal.
pub struct FactCollector {
    plan: FactPlan,
    path: PathBuf,
    module: String,
    package: Option<String>,
    imports: Vec<ImportFact>,
    classes: Vec<ClassFact>,
    references: Vec<ReferenceFact>,
    locals: Vec<LocalFact>,
    collections: Vec<Span>,
    class_stack: Vec<usize>,
}

impl FactCollector {
    #[must_use]
    pub fn new(path: &Path, module: &str, plan: FactPlan) -> Self {
        Self {
            plan,
            path: path.to_path_buf(),
            module: module.to_string(),
            package: None,
            imports: Vec::new(),
            classes: Vec::new(),
            references: Vec::new(),
            locals: Vec::new(),
            collections: Vec::new(),
            class_stack: Vec::new(),
        }
    }

    pub fn enter_script(&mut self, script: &Script) {
        self.package = script.package.as_ref().map(|package| package.name.clone());
        if self.plan.contains(FactPlan::IMPORTS) {
            self.imports = script
                .imports
                .iter()
                .map(|import| ImportFact {
                    path: import.path.clone(),
                    alias: import.alias.clone(),
                    is_static: import.is_static,
                    suppressed_rules: import.suppressed_rules.clone(),
                    span: import.span,
                })
                .collect();
        }
    }

    pub fn enter_class(&mut self, class: &ClassDecl) {
        if !self.plan.contains(FactPlan::CLASSES) {
            return;
        }
        let outer = self
            .class_stack
            .last()
            .and_then(|index| self.classes.get(*index))
            .map(|class| class.fqn.clone());
        let fqn = match &outer {
            Some(outer) => format!("{outer}${}", class.name),
            None => match &self.package {
                Some(package) => format!("{package}.{}", class.name),
                None => class.name.clone(),
            },
        };
        let annotations = if self.plan.contains(FactPlan::ANNOTATIONS) {
            class
                .annotation_details
                .iter()
                .map(AnnotationFact::from_ast)
                .collect()
        } else {
            Vec::new()
        };
        let fact = ClassFact {
            fqn: fqn.clone(),
            name: class.name.clone(),
            package: self.package.clone(),
            module: self.module.clone(),
            kind: class.kind,
            is_abstract: class.is_abstract,
            is_nested: outer.is_some(),
            annotations,
            extends: class.extends.clone(),
            implements: class.implements.clone(),
            methods: Vec::new(),
            fields: Vec::new(),
            span: class.span,
        };
        if self.plan.contains(FactPlan::TYPE_REFS) {
            if let Some(extends) = &class.extends {
                self.references.push(ReferenceFact {
                    from: fqn.clone(),
                    to: extends.clone(),
                    kind: ReferenceKind::Extends,
                    span: class.span,
                });
            }
            for interface in &class.implements {
                self.references.push(ReferenceFact {
                    from: fqn.clone(),
                    to: interface.clone(),
                    kind: ReferenceKind::Implements,
                    span: class.span,
                });
            }
            if self.plan.contains(FactPlan::ANNOTATIONS) {
                for annotation in &class.annotation_details {
                    self.references.push(ReferenceFact {
                        from: fqn.clone(),
                        to: annotation.name.clone(),
                        kind: ReferenceKind::Annotation,
                        span: class.span,
                    });
                }
            }
        }
        let index = self.classes.len();
        self.classes.push(fact);
        self.class_stack.push(index);
    }

    pub fn exit_class(&mut self) {
        self.class_stack.pop();
    }

    pub fn enter_field(&mut self, field: &groovylint_syntax::ast::FieldDecl) {
        let Some(index) = self.class_stack.last().copied() else {
            return;
        };
        let owner = self.classes[index].fqn.clone();
        // A field's declared type is a dependency whether or not any rule inspects
        // the member, so the reference is collected before the member facts are
        // gated: a config with only dependency rules used to see no field types at
        // all, and therefore none of the dependencies they declare.
        self.field_type_reference(field, &owner);
        if !self.plan.contains(FactPlan::FIELDS) {
            return;
        }
        let fact = self.field_fact(field, &owner);
        self.classes[index].fields.push(fact);
    }

    fn field_type_reference(&mut self, field: &groovylint_syntax::ast::FieldDecl, owner: &str) {
        if !self.plan.contains(FactPlan::TYPE_REFS) {
            return;
        }
        let Some(type_name) = &field.type_name else {
            return;
        };
        self.references.push(ReferenceFact {
            from: owner.to_string(),
            to: type_name.clone(),
            kind: ReferenceKind::FieldType,
            span: field.span,
        });
        if !self.plan.contains(FactPlan::ANNOTATIONS) {
            return;
        }
        for annotation in &field.annotation_details {
            self.references.push(ReferenceFact {
                from: owner.to_string(),
                to: annotation.name.clone(),
                kind: ReferenceKind::Annotation,
                span: field.span,
            });
        }
    }

    pub fn enter_method(&mut self, method: &MethodDecl) {
        let class_index = self.class_stack.last().copied();
        let owner = class_index.map_or_else(
            || self.reference_owner(),
            |index| self.classes[index].fqn.clone(),
        );
        // Same rule as fields: the signature is a dependency even when no rule looks
        // at the member itself.
        self.method_type_references(method, &owner);
        let Some(index) = class_index else {
            return;
        };
        if !self.plan.contains(FactPlan::METHODS) {
            return;
        }
        let fact = self.method_fact(method, &owner);
        self.classes[index].methods.push(fact);
    }

    fn method_type_references(&mut self, method: &MethodDecl, owner: &str) {
        if !self.plan.contains(FactPlan::TYPE_REFS) {
            return;
        }
        if let Some(return_type) = &method.return_type {
            self.references.push(ReferenceFact {
                from: owner.to_string(),
                to: return_type.clone(),
                kind: ReferenceKind::ReturnType,
                span: method.span,
            });
        }
        for argument in &method.return_type_arguments {
            self.references.push(ReferenceFact {
                from: owner.to_string(),
                to: argument.clone(),
                kind: ReferenceKind::ReturnType,
                span: method.span,
            });
        }
        for param in &method.params {
            let Some(type_name) = &param.type_name else {
                continue;
            };
            self.references.push(ReferenceFact {
                from: owner.to_string(),
                to: type_name.clone(),
                kind: ReferenceKind::ParamType,
                span: param.span,
            });
        }
        if !self.plan.contains(FactPlan::ANNOTATIONS) {
            return;
        }
        for annotation in &method.annotation_details {
            self.references.push(ReferenceFact {
                from: owner.to_string(),
                to: annotation.name.clone(),
                kind: ReferenceKind::Annotation,
                span: method.span,
            });
        }
    }

    pub fn enter_stmt(&mut self, stmt: &Stmt) {
        if self.plan.contains(FactPlan::LOCALS)
            && let Stmt::VarDecl(decl) = stmt
        {
            self.locals.push(LocalFact {
                name: decl.name.clone(),
                type_name: decl.type_name.clone(),
                initializer_type: decl.init.as_ref().and_then(new_type),
                span: decl.span,
            });
        }
        if !self.plan.contains(FactPlan::TYPE_REFS) {
            return;
        }
        {
            let owner = self.reference_owner();
            match stmt {
                Stmt::VarDecl(decl) => {
                    if let Some(type_name) = &decl.type_name {
                        self.references.push(ReferenceFact {
                            from: owner.clone(),
                            to: type_name.clone(),
                            kind: ReferenceKind::LocalType,
                            span: decl.span,
                        });
                    }
                }
                Stmt::ForEach(for_each) => {
                    if let Some(type_name) = &for_each.var_type {
                        self.references.push(ReferenceFact {
                            from: owner.clone(),
                            to: type_name.clone(),
                            kind: ReferenceKind::LocalType,
                            span: for_each.span,
                        });
                    }
                }
                Stmt::Try(try_stmt) => {
                    for catch in &try_stmt.catches {
                        for type_name in &catch.type_names {
                            self.references.push(ReferenceFact {
                                from: owner.clone(),
                                to: type_name.clone(),
                                kind: ReferenceKind::CatchType,
                                span: catch.span,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn enter_expr(&mut self, expr: &Expr) {
        if self.plan.contains(FactPlan::CONTAINERS)
            && matches!(expr.kind, ExprKind::List(_) | ExprKind::Map(_))
        {
            self.collections.push(expr.span);
        }
        if !self.plan.contains(FactPlan::TYPE_REFS) {
            return;
        }
        let owner = self.reference_owner();
        match &expr.kind {
            ExprKind::New { type_name, .. } => self.references.push(ReferenceFact {
                from: owner,
                to: type_name.clone(),
                kind: ReferenceKind::New,
                span: expr.span,
            }),
            ExprKind::Cast { type_name, .. } => self.references.push(ReferenceFact {
                from: owner,
                to: type_name.clone(),
                kind: ReferenceKind::Cast,
                span: expr.span,
            }),
            ExprKind::Property {
                receiver,
                name,
                safe: false,
            } if name == "class" => {
                if let ExprKind::Variable(base) = &receiver.kind {
                    self.references.push(ReferenceFact {
                        from: owner,
                        to: base.clone(),
                        kind: ReferenceKind::ClassLiteral,
                        span: expr.span,
                    });
                }
            }
            ExprKind::Property { .. } | ExprKind::Variable(_) => {
                if let Some(name) = dotted_name(expr) {
                    self.references.push(ReferenceFact {
                        from: owner,
                        to: name,
                        kind: ReferenceKind::QualifiedName,
                        span: expr.span,
                    });
                }
            }
            ExprKind::Binary {
                op: BinaryOp::InstanceOf,
                right,
                ..
            } => {
                if let Some(name) = dotted_name(right) {
                    self.references.push(ReferenceFact {
                        from: owner,
                        to: name,
                        kind: ReferenceKind::InstanceOf,
                        span: expr.span,
                    });
                }
            }
            ExprKind::Closure { params, .. } => {
                for param in params {
                    if let Some(type_name) = &param.type_name {
                        self.references.push(ReferenceFact {
                            from: owner.clone(),
                            to: type_name.clone(),
                            kind: ReferenceKind::ClosureParam,
                            span: param.span,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn finish(self) -> FileFacts {
        FileFacts {
            path: self.path,
            module: self.module,
            package: self.package,
            plan: self.plan,
            imports: self.imports,
            classes: self.classes,
            references: self.references,
            locals: self.locals,
            collections: self.collections,
        }
    }

    fn owner(&self) -> Option<&str> {
        self.class_stack
            .last()
            .and_then(|index| self.classes.get(*index))
            .map(|class| class.fqn.as_str())
    }

    fn reference_owner(&self) -> String {
        self.owner().map_or_else(
            || {
                self.package.as_ref().map_or_else(
                    || "<script>".to_string(),
                    |package| format!("{package}.<script>"),
                )
            },
            ToString::to_string,
        )
    }

    fn field_fact(&mut self, field: &groovylint_syntax::ast::FieldDecl, owner: &str) -> FieldFact {
        FieldFact {
            owner: owner.to_string(),
            name: field.name.clone(),
            type_name: field.type_name.clone(),
            annotations: if self.plan.contains(FactPlan::ANNOTATIONS) {
                field
                    .annotation_details
                    .iter()
                    .map(AnnotationFact::from_ast)
                    .collect()
            } else {
                Vec::new()
            },
            modifiers: field_modifiers(field),
            initializer: field.init.as_ref().and_then(initializer_fact),
            initializer_type: field.init.as_ref().and_then(new_type),
            span: field.span,
        }
    }

    fn method_fact(&mut self, method: &MethodDecl, owner: &str) -> MethodFact {
        let parameters = if self.plan.contains(FactPlan::PARAMS) {
            method
                .params
                .iter()
                .map(|param| ParameterFact {
                    name: param.name.clone(),
                    type_name: param.type_name.clone(),
                    annotations: if self.plan.contains(FactPlan::ANNOTATIONS) {
                        param
                            .annotation_details
                            .iter()
                            .map(AnnotationFact::from_ast)
                            .collect()
                    } else {
                        Vec::new()
                    },
                })
                .collect()
        } else {
            Vec::new()
        };
        MethodFact {
            owner: owner.to_string(),
            name: method.name.clone(),
            return_type: method.return_type.clone(),
            return_type_arguments: method.return_type_arguments.clone(),
            returns: match &method.body {
                Some(body) => return_kinds(body),
                None => Vec::new(),
            },
            delegation: method.body.as_ref().and_then(delegation_fact),
            annotations: if self.plan.contains(FactPlan::ANNOTATIONS) {
                method
                    .annotation_details
                    .iter()
                    .map(AnnotationFact::from_ast)
                    .collect()
            } else {
                Vec::new()
            },
            modifiers: method_modifiers(method),
            parameter_types: method
                .params
                .iter()
                .map(|param| {
                    param
                        .type_name
                        .clone()
                        .unwrap_or_else(|| "<untyped>".to_string())
                })
                .collect(),
            parameters,
            span: method.span,
        }
    }
}

/// Extract facts from a parsed script.
#[must_use]
pub fn collect(path: &Path, module: &str, script: &Script) -> FileFacts {
    let package = script.package.as_ref().map(|package| package.name.clone());
    let imports = script
        .imports
        .iter()
        .map(|import| ImportFact {
            path: import.path.clone(),
            alias: import.alias.clone(),
            is_static: import.is_static,
            suppressed_rules: import.suppressed_rules.clone(),
            span: import.span,
        })
        .collect();
    let mut facts = FileFacts {
        path: path.to_path_buf(),
        module: module.to_string(),
        package: package.clone(),
        plan: FactPlan::all(),
        imports,
        classes: Vec::new(),
        references: Vec::new(),
        locals: Vec::new(),
        collections: Vec::new(),
    };
    for item in &script.items {
        collect_item(item, module, package.as_deref(), None, &mut facts);
    }
    facts
}

fn collect_item(
    item: &Item,
    module: &str,
    package: Option<&str>,
    outer: Option<&str>,
    facts: &mut FileFacts,
) {
    match item {
        Item::Class(class) => collect_class(class, module, package, outer, facts),
        Item::Method(method) => collect_top_method(method, module, package, facts),
        Item::Field(field) => collect_top_field(field, module, package, facts),
        Item::Group(items) => {
            for item in items {
                collect_item(item, module, package, outer, facts);
            }
        }
        Item::Initializer(_) | Item::Statement(_) => {}
    }
}

fn collect_class(
    class: &ClassDecl,
    module: &str,
    package: Option<&str>,
    outer: Option<&str>,
    facts: &mut FileFacts,
) {
    let fqn = match outer {
        Some(outer) => format!("{outer}${}", class.name),
        None => match package {
            Some(package) => format!("{package}.{}", class.name),
            None => class.name.clone(),
        },
    };
    let is_nested = outer.is_some();
    let mut class_fact = ClassFact {
        fqn: fqn.clone(),
        name: class.name.clone(),
        package: package.map(ToString::to_string),
        module: module.to_string(),
        kind: class.kind,
        is_abstract: class.is_abstract,
        is_nested,
        annotations: class
            .annotation_details
            .iter()
            .map(AnnotationFact::from_ast)
            .collect(),
        extends: class.extends.clone(),
        implements: class.implements.clone(),
        methods: Vec::new(),
        fields: Vec::new(),
        span: class.span,
    };
    if let Some(extends) = &class.extends {
        facts.references.push(ReferenceFact {
            from: fqn.clone(),
            to: extends.clone(),
            kind: ReferenceKind::Extends,
            span: class.span,
        });
    }
    for interface in &class.implements {
        facts.references.push(ReferenceFact {
            from: fqn.clone(),
            to: interface.clone(),
            kind: ReferenceKind::Implements,
            span: class.span,
        });
    }
    for annotation in &class.annotation_details {
        facts.references.push(ReferenceFact {
            from: fqn.clone(),
            to: annotation.name.clone(),
            kind: ReferenceKind::Annotation,
            span: class.span,
        });
    }
    for member in &class.members {
        match member {
            Item::Field(field) => {
                let fact = field_fact(field, &fqn, facts);
                class_fact.fields.push(fact);
            }
            Item::Method(method) => {
                let fact = method_fact(method, &fqn, facts);
                class_fact.methods.push(fact);
            }
            Item::Class(nested) => collect_class(nested, module, package, Some(&fqn), facts),
            Item::Group(items) => {
                for item in items {
                    match item {
                        Item::Field(field) => {
                            let fact = field_fact(field, &fqn, facts);
                            class_fact.fields.push(fact);
                        }
                        Item::Method(method) => {
                            let fact = method_fact(method, &fqn, facts);
                            class_fact.methods.push(fact);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    facts.classes.push(class_fact);
}

fn collect_top_method(
    method: &MethodDecl,
    module: &str,
    package: Option<&str>,
    facts: &mut FileFacts,
) {
    let owner = package.unwrap_or_default().to_string();
    let _ = module;
    let _ = method_fact(method, &owner, facts);
}

fn collect_top_field(
    field: &groovylint_syntax::ast::FieldDecl,
    module: &str,
    package: Option<&str>,
    facts: &mut FileFacts,
) {
    let owner = package.unwrap_or_default().to_string();
    let _ = module;
    let _ = field_fact(field, &owner, facts);
}

fn field_fact(
    field: &groovylint_syntax::ast::FieldDecl,
    owner: &str,
    facts: &mut FileFacts,
) -> FieldFact {
    if let Some(type_name) = &field.type_name {
        facts.references.push(ReferenceFact {
            from: owner.to_string(),
            to: type_name.clone(),
            kind: ReferenceKind::FieldType,
            span: field.span,
        });
    }
    for annotation in &field.annotation_details {
        facts.references.push(ReferenceFact {
            from: owner.to_string(),
            to: annotation.name.clone(),
            kind: ReferenceKind::Annotation,
            span: field.span,
        });
    }
    FieldFact {
        owner: owner.to_string(),
        name: field.name.clone(),
        type_name: field.type_name.clone(),
        annotations: field
            .annotation_details
            .iter()
            .map(AnnotationFact::from_ast)
            .collect(),
        modifiers: field_modifiers(field),
        initializer: field.init.as_ref().and_then(initializer_fact),
        initializer_type: field.init.as_ref().and_then(new_type),
        span: field.span,
    }
}

fn method_fact(method: &MethodDecl, owner: &str, facts: &mut FileFacts) -> MethodFact {
    if let Some(return_type) = &method.return_type {
        facts.references.push(ReferenceFact {
            from: owner.to_string(),
            to: return_type.clone(),
            kind: ReferenceKind::ReturnType,
            span: method.span,
        });
    }
    for argument in &method.return_type_arguments {
        facts.references.push(ReferenceFact {
            from: owner.to_string(),
            to: argument.clone(),
            kind: ReferenceKind::ReturnType,
            span: method.span,
        });
    }
    let mut parameters = Vec::new();
    for param in &method.params {
        if let Some(type_name) = &param.type_name {
            facts.references.push(ReferenceFact {
                from: owner.to_string(),
                to: type_name.clone(),
                kind: ReferenceKind::ParamType,
                span: param.span,
            });
        }
        for annotation in &param.annotation_details {
            facts.references.push(ReferenceFact {
                from: owner.to_string(),
                to: annotation.name.clone(),
                kind: ReferenceKind::Annotation,
                span: param.span,
            });
        }
        parameters.push(ParameterFact {
            name: param.name.clone(),
            type_name: param.type_name.clone(),
            annotations: param
                .annotation_details
                .iter()
                .map(AnnotationFact::from_ast)
                .collect(),
        });
    }
    for annotation in &method.annotation_details {
        facts.references.push(ReferenceFact {
            from: owner.to_string(),
            to: annotation.name.clone(),
            kind: ReferenceKind::Annotation,
            span: method.span,
        });
    }
    if let Some(body) = &method.body {
        collect_block_references(body, owner, facts);
    }
    MethodFact {
        owner: owner.to_string(),
        name: method.name.clone(),
        return_type: method.return_type.clone(),
        return_type_arguments: method.return_type_arguments.clone(),
        returns: match &method.body {
            Some(body) => return_kinds(body),
            None => Vec::new(),
        },
        delegation: method.body.as_ref().and_then(delegation_fact),
        annotations: method
            .annotation_details
            .iter()
            .map(AnnotationFact::from_ast)
            .collect(),
        modifiers: method_modifiers(method),
        parameter_types: method
            .params
            .iter()
            .map(|param| {
                param
                    .type_name
                    .clone()
                    .unwrap_or_else(|| "<untyped>".to_string())
            })
            .collect(),
        parameters,
        span: method.span,
    }
}

/// Extracts the "only forwards" shape from a method body.
///
/// Accepted forms, optionally preceded by assertion calls:
/// `return target.call(...)`, `var x = target.call(...); return x`,
/// `var x; x = target.call(...); return x`, and `target.call(...)`.
fn delegation_fact(block: &Block) -> Option<DelegationFact> {
    let statements = &block.statements;
    let last = statements.last()?;
    match last {
        Stmt::Return(returned) => {
            let value = returned.value.as_ref()?;
            if let Some((receiver, callee)) = call_on_receiver(value) {
                let leading_calls = leading_calls(&statements[..statements.len() - 1])?;
                return Some(DelegationFact {
                    receiver,
                    callee,
                    stored_in: None,
                    leading_calls,
                    is_void: false,
                });
            }
            let ExprKind::Variable(local) = &value.kind else {
                return None;
            };
            let n = statements.len();
            let previous = statements.get(n.checked_sub(2)?)?;
            let (receiver, callee, leading_end) = match previous {
                Stmt::VarDecl(decl) if decl.name == *local => {
                    let (receiver, callee) = call_on_receiver(decl.init.as_ref()?)?;
                    (receiver, callee, n - 2)
                }
                Stmt::Expr(expr) => {
                    let ExprKind::Assign {
                        target,
                        op: AssignOp::Assign,
                        value,
                    } = &expr.kind
                    else {
                        return None;
                    };
                    if !matches!(&target.kind, ExprKind::Variable(name) if name == local) {
                        return None;
                    }
                    let (receiver, callee) = call_on_receiver(value)?;
                    let leading_end = if n >= 3
                        && matches!(
                            &statements[n - 3],
                            Stmt::VarDecl(decl) if decl.name == *local && decl.init.is_none()
                        ) {
                        n - 3
                    } else {
                        n - 2
                    };
                    (receiver, callee, leading_end)
                }
                _ => return None,
            };
            let leading_calls = leading_calls(&statements[..leading_end])?;
            Some(DelegationFact {
                receiver,
                callee,
                stored_in: Some(local.clone()),
                leading_calls,
                is_void: false,
            })
        }
        Stmt::Expr(expr) => {
            let (receiver, callee) = call_on_receiver(expr)?;
            let leading_calls = leading_calls(&statements[..statements.len() - 1])?;
            Some(DelegationFact {
                receiver,
                callee,
                stored_in: None,
                leading_calls,
                is_void: true,
            })
        }
        _ => None,
    }
}

/// Every leading statement must be a call whose receiver is a simple name
/// (an assertion helper); their receivers are returned for policy checks.
fn leading_calls(statements: &[Stmt]) -> Option<Vec<String>> {
    let mut receivers = Vec::new();
    for statement in statements {
        let Stmt::Expr(expr) = statement else {
            return None;
        };
        let (receiver, _) = call_on_receiver(expr)?;
        receivers.push(receiver);
    }
    Some(receivers)
}

/// `receiver.method(...)`, with `receiver` being `name` or `this.name`.
fn call_on_receiver(expr: &Expr) -> Option<(String, String)> {
    let ExprKind::Call {
        receiver: Some(receiver),
        name,
        ..
    } = &expr.kind
    else {
        return None;
    };
    let receiver = match &receiver.kind {
        ExprKind::Variable(name) => name.clone(),
        ExprKind::Property {
            receiver: inner,
            name,
            ..
        } if matches!(inner.kind, ExprKind::This) => name.clone(),
        _ => return None,
    };
    Some((receiver, name.clone()))
}

/// Collects the method's own returns, descending only through statements.
///
/// A closure is an expression, so its `return` belongs to the closure and not to the
/// enclosing method; staying out of expressions keeps the two apart without a scope
/// model.
fn return_kinds(block: &Block) -> Vec<ReturnKind> {
    let mut returns = Vec::new();
    for statement in &block.statements {
        collect_return_kinds(statement, &mut returns);
    }
    returns
}

fn collect_return_kinds(statement: &Stmt, returns: &mut Vec<ReturnKind>) {
    match statement {
        Stmt::Return(statement) => returns.push(classify_return(statement.value.as_ref())),
        Stmt::Block(block) => {
            for inner in &block.statements {
                collect_return_kinds(inner, returns);
            }
        }
        Stmt::If(statement) => {
            collect_return_kinds(&statement.then_branch, returns);
            if let Some(otherwise) = &statement.else_branch {
                collect_return_kinds(otherwise, returns);
            }
        }
        Stmt::Try(statement) => {
            for inner in &statement.body.statements {
                collect_return_kinds(inner, returns);
            }
            for catch in &statement.catches {
                for inner in &catch.body.statements {
                    collect_return_kinds(inner, returns);
                }
            }
            if let Some(finally) = &statement.finally {
                for inner in &finally.statements {
                    collect_return_kinds(inner, returns);
                }
            }
        }
        Stmt::Synchronized(statement) => collect_return_kinds(&statement.body, returns),
        Stmt::While(statement) => collect_return_kinds(&statement.body, returns),
        Stmt::DoWhile(statement) => collect_return_kinds(&statement.body, returns),
        Stmt::For(statement) => collect_return_kinds(&statement.body, returns),
        Stmt::ForEach(statement) => collect_return_kinds(&statement.body, returns),
        Stmt::Switch(statement) => {
            for case in &statement.cases {
                for inner in &case.body {
                    collect_return_kinds(inner, returns);
                }
            }
        }
        _ => {}
    }
}

fn classify_return(value: Option<&Expr>) -> ReturnKind {
    let Some(value) = value else {
        return ReturnKind::Other;
    };
    match &value.kind {
        ExprKind::Literal(Literal::Null) => ReturnKind::Null,
        ExprKind::Literal(_) => ReturnKind::Literal,
        ExprKind::Variable(name) => ReturnKind::Identifier(name.clone()),
        ExprKind::Property {
            receiver,
            name,
            safe: false,
        } => match &receiver.kind {
            ExprKind::Variable(owner) => ReturnKind::Member {
                owner: owner.clone(),
                member: name.clone(),
            },
            _ => ReturnKind::Other,
        },
        _ => ReturnKind::Other,
    }
}

fn collect_block_references(block: &Block, owner: &str, facts: &mut FileFacts) {
    for statement in &block.statements {
        collect_stmt_references(statement, owner, facts);
    }
}

fn collect_stmt_references(stmt: &Stmt, owner: &str, facts: &mut FileFacts) {
    match stmt {
        Stmt::Block(block) => collect_block_references(block, owner, facts),
        Stmt::VarDecl(decl) => {
            if let Some(type_name) = &decl.type_name {
                facts.references.push(ReferenceFact {
                    from: owner.to_string(),
                    to: type_name.clone(),
                    kind: ReferenceKind::LocalType,
                    span: decl.span,
                });
            }
            if let Some(init) = &decl.init {
                collect_expr_references(init, owner, facts);
            }
        }
        Stmt::Expr(expr)
        | Stmt::Return(groovylint_syntax::ast::ReturnStmt {
            value: Some(expr), ..
        })
        | Stmt::Throw(groovylint_syntax::ast::ThrowStmt { value: expr, .. }) => {
            collect_expr_references(expr, owner, facts);
        }
        Stmt::If(branch) => {
            collect_expr_references(&branch.condition, owner, facts);
            collect_stmt_references(&branch.then_branch, owner, facts);
            if let Some(else_branch) = &branch.else_branch {
                collect_stmt_references(else_branch, owner, facts);
            }
        }
        Stmt::While(statement) => {
            collect_expr_references(&statement.condition, owner, facts);
            collect_stmt_references(&statement.body, owner, facts);
        }
        Stmt::DoWhile(statement) => {
            collect_stmt_references(&statement.body, owner, facts);
            collect_expr_references(&statement.condition, owner, facts);
        }
        Stmt::For(statement) => {
            if let Some(init) = &statement.init {
                collect_stmt_references(init, owner, facts);
            }
            if let Some(condition) = &statement.condition {
                collect_expr_references(condition, owner, facts);
            }
            if let Some(update) = &statement.update {
                collect_expr_references(update, owner, facts);
            }
            collect_stmt_references(&statement.body, owner, facts);
        }
        Stmt::ForEach(statement) => {
            collect_expr_references(&statement.iterable, owner, facts);
            collect_stmt_references(&statement.body, owner, facts);
        }
        Stmt::Try(statement) => {
            collect_block_references(&statement.body, owner, facts);
            for catch in &statement.catches {
                collect_block_references(&catch.body, owner, facts);
            }
            if let Some(finally) = &statement.finally {
                collect_block_references(finally, owner, facts);
            }
        }
        Stmt::Synchronized(statement) => {
            collect_expr_references(&statement.expression, owner, facts);
            collect_stmt_references(&statement.body, owner, facts);
        }
        Stmt::Switch(statement) => {
            collect_expr_references(&statement.expression, owner, facts);
            for case in &statement.cases {
                for statement in &case.body {
                    collect_stmt_references(statement, owner, facts);
                }
            }
        }
        Stmt::Assert(statement) => {
            collect_expr_references(&statement.condition, owner, facts);
            if let Some(message) = &statement.message {
                collect_expr_references(message, owner, facts);
            }
        }
        _ => {}
    }
}

fn collect_expr_references(expr: &Expr, owner: &str, facts: &mut FileFacts) {
    match &expr.kind {
        ExprKind::New {
            type_name,
            args,
            body,
        } => {
            facts.references.push(ReferenceFact {
                from: owner.to_string(),
                to: type_name.clone(),
                kind: ReferenceKind::New,
                span: expr.span,
            });
            for arg in args {
                collect_expr_references(arg, owner, facts);
            }
            if let Some(items) = body {
                for item in items {
                    if let Item::Field(field) = item {
                        let _ = field_fact(field, owner, facts);
                    }
                }
            }
        }
        ExprKind::Cast { expr, type_name } => {
            facts.references.push(ReferenceFact {
                from: owner.to_string(),
                to: type_name.clone(),
                kind: ReferenceKind::Cast,
                span: expr.span,
            });
            collect_expr_references(expr, owner, facts);
        }
        ExprKind::Call { receiver, args, .. } => {
            if let Some(receiver) = receiver {
                collect_expr_references(receiver, owner, facts);
            }
            for arg in args {
                collect_expr_references(arg, owner, facts);
            }
        }
        ExprKind::Property { receiver, .. }
        | ExprKind::Index {
            target: receiver, ..
        } => {
            collect_expr_references(receiver, owner, facts);
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_references(left, owner, facts);
            collect_expr_references(right, owner, facts);
        }
        ExprKind::Unary { operand, .. } => collect_expr_references(operand, owner, facts),
        ExprKind::Assign { target, value, .. } => {
            collect_expr_references(target, owner, facts);
            collect_expr_references(value, owner, facts);
        }
        ExprKind::Ternary {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_references(condition, owner, facts);
            collect_expr_references(then_expr, owner, facts);
            collect_expr_references(else_expr, owner, facts);
        }
        ExprKind::List(items) => {
            for item in items {
                collect_expr_references(item, owner, facts);
            }
        }
        ExprKind::Map(entries) => {
            for (key, value) in entries {
                collect_expr_references(key, owner, facts);
                collect_expr_references(value, owner, facts);
            }
        }
        ExprKind::Closure { body, .. } => collect_block_references(body, owner, facts),
        ExprKind::NamedArg { value, .. } => collect_expr_references(value, owner, facts),
        _ => {}
    }
}

fn method_modifiers(method: &MethodDecl) -> Vec<String> {
    let mut modifiers = Vec::new();
    push_modifier(&mut modifiers, method.is_static, "static");
    push_modifier(&mut modifiers, method.is_public, "public");
    push_modifier(&mut modifiers, method.is_protected, "protected");
    push_modifier(&mut modifiers, method.is_private, "private");
    push_modifier(&mut modifiers, method.is_abstract, "abstract");
    push_modifier(&mut modifiers, method.is_final, "final");
    modifiers
}

fn field_modifiers(field: &groovylint_syntax::ast::FieldDecl) -> Vec<String> {
    let mut modifiers = Vec::new();
    push_modifier(&mut modifiers, field.is_static, "static");
    push_modifier(&mut modifiers, field.is_public, "public");
    push_modifier(&mut modifiers, field.is_protected, "protected");
    push_modifier(&mut modifiers, field.is_private, "private");
    push_modifier(&mut modifiers, field.is_final, "final");
    modifiers
}

fn push_modifier(modifiers: &mut Vec<String>, present: bool, name: &str) {
    if present {
        modifiers.push(name.to_string());
    }
}

/// Returns the module directory for a source path by looking for the nearest
/// build file, falling back to the first directory under `root`.
#[must_use]
pub fn module_for(path: &Path, root: &Path) -> String {
    let mut current = path.parent();
    while let Some(directory) = current {
        if directory.join("build.gradle").is_file() || directory.join("build.gradle.kts").is_file()
        {
            return relative_module(directory, root);
        }
        if directory == root {
            break;
        }
        current = directory.parent();
    }
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.components().next().map_or_else(
        || "root".to_string(),
        |component| component.as_os_str().to_string_lossy().to_string(),
    )
}

fn relative_module(directory: &Path, root: &Path) -> String {
    let relative = directory.strip_prefix(root).unwrap_or(directory);
    let parts: Vec<String> = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    if parts.is_empty() {
        "root".to_string()
    } else {
        parts.join(":")
    }
}
