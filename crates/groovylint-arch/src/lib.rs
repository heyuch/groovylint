//! Architecture rule model and TOML parser.
//!
//! This crate exists to validate the DSL by forcing it into Rust types. It is
//! intentionally independent of the analyzer: the parser only builds an
//! `ArchConfig`; project evaluation can resolve targets and facts later.
//!
//! Canonical TOML uses nested tables, not multiline inline tables:
//!
//! ```toml
//! [targets.domain-module]
//! type = "module"
//! name = "*-domain"
//!
//! [targets.domain-class]
//! type = "class"
//! in = "domain-module"
//! ```
//!
//! Inline tables are accepted but TOML requires them to be single-line. `type`
//! is the built-in target type and `kind` selects the class declaration kind.
//! Fields are not targets; `type` is a field member selector inside
//! `allFields`.

mod error;
mod eval;
mod model;
mod parse;
mod plan;
mod project;
mod structure;

pub use error::{ParseError, Result};
pub use eval::{ArchFinding, ArchReport, RunMode, check, check_in};
// Facts are shared infrastructure; re-exported here so callers keep one import
// path for "everything the architecture engine produces and consumes".
pub use groovylint_semantics::facts;
pub use groovylint_semantics::facts::{
    ClassFact, ClassId, FactCollector, FactPlan, FieldFact, FieldId, FileFacts, FileReferences,
    FileSymbols, ImportFact, MethodFact, MethodId, ReferenceFact, ReferenceKind, collect,
    module_for,
};
pub use model::{
    AnnotationArgument, ArchConfig, ClassKind, ClassPredicate, ClassTarget, ConstantSpec,
    Constraint, Count, FieldPredicate, MemberKind, MemberPredicate, MethodPredicate, MethodTarget,
    ModulePredicate, ModuleTarget, Must, PackagePredicate, PackageTarget, ParamPredicate,
    PatternList, ProjectConfig, RoleRef, Rule, RuleScope, Severity, SourceSet, StructureGroup,
    StructureRole, Target, TargetRef, TargetType, TypeValue, Visibility,
};
pub use parse::parse;
pub use plan::fact_plan;
pub use project::{Project, ReturnNullness};
