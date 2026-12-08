//! Semantic infrastructure shared by the analyzers.
//!
//! This crate sits above `groovylint-syntax` and below every consumer: the rule
//! engine, the architecture evaluator, and the nullness analysis. It owns the
//! two things those analyzers must agree on:
//!
//! - [`facts`]: compact per-file declarations and references, collected during
//!   one AST traversal;
//! - [`mod@cfg`]: the statement-level control-flow graph, analysis-agnostic and
//!   independent of the AST borrow.
//!
//! Nothing here knows about rule configuration, architecture targets, or
//! diagnostics, so both directions of the dependency stay downwards.

pub mod cfg;
pub mod containers;
pub mod facts;
pub mod paths;
pub mod project;
pub mod visibility;

pub use containers::ContainerIndex;
pub use facts::{
    ClassFact, ClassId, FactCollector, FactPlan, FieldFact, FieldId, FileFacts, FileReferences,
    FileSymbols, ImportFact, InitializerArg, InitializerFact, LocalFact, MethodFact, MethodId,
    ReferenceFact, ReferenceKind, collect, module_for,
};
pub use paths::PathIndex;
pub use project::{
    EnumConstant, EnumIndex, I18nIndex, I18nSink, ProjectIndex, ProjectIndexNeeds, TypeEntry,
    TypeIndex, TypeMethod, resolve_type, strip_generics, type_matches,
};
pub use visibility::{EnumVisibility, VisibilityAllow, pattern_matches};
