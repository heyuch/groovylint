//! Built-in rule registry.

use groovylint_semantics::{FactPlan, ProjectIndexNeeds};

use crate::rule::{AstRule, FileRule, RuleMeta, RuleProperties, TokenRule};
use crate::rules::unnecessary_semicolon::{
    META as UNNECESSARY_SEMICOLON_META, UnnecessarySemicolonRule,
};

/// An instance of one rule capability for a single file.
pub enum RuleInstanceImpl {
    /// AST rule instance.
    Ast(Box<dyn AstRule>),
    /// Token rule instance.
    Token(Box<dyn TokenRule>),
    /// File rule instance.
    File(Box<dyn FileRule>),
}

impl RuleInstanceImpl {
    /// Applies properties to the underlying rule.
    pub fn configure(&mut self, properties: &RuleProperties) -> Result<(), String> {
        match self {
            Self::Ast(rule) => rule.configure(properties),
            Self::Token(rule) => rule.configure(properties),
            Self::File(rule) => rule.configure(properties),
        }
    }

    /// Returns the facts requested by the underlying rule.
    #[must_use]
    pub fn facts(&self) -> Option<FactPlan> {
        match self {
            Self::Ast(rule) => rule.facts(),
            Self::Token(rule) => rule.facts(),
            Self::File(rule) => rule.facts(),
        }
    }

    /// Returns the project indexes requested by the underlying rule.
    #[must_use]
    pub fn project_index(&self) -> ProjectIndexNeeds {
        match self {
            Self::Ast(rule) => rule.project_index(),
            Self::Token(rule) => rule.project_index(),
            Self::File(rule) => rule.project_index(),
        }
    }
}

/// A registered rule and its factory.
#[derive(Clone, Copy)]
pub struct RuleDescriptor {
    /// Static metadata.
    pub meta: RuleMeta,
    /// Creates a fresh per-file instance.
    pub factory: fn() -> RuleInstanceImpl,
}

/// The built-in rule registry.
pub struct RuleRegistry {
    descriptors: Vec<RuleDescriptor>,
}

impl RuleRegistry {
    /// Creates the built-in registry.
    #[must_use]
    pub fn builtin() -> Self {
        let mut descriptors = vec![descriptor(UNNECESSARY_SEMICOLON_META, || {
            RuleInstanceImpl::Token(Box::new(UnnecessarySemicolonRule))
        })];
        descriptors.extend(crate::rules::empty_blocks::descriptors());
        descriptors.extend(crate::rules::conditionals::descriptors());
        descriptors.extend(crate::rules::finally::descriptors());
        descriptors.extend(crate::rules::api_usage::descriptors());
        descriptors.extend(crate::rules::empty_declarations::descriptors());
        descriptors.extend(crate::rules::unary::descriptors());
        descriptors.extend(crate::rules::class_design::descriptors());
        descriptors.extend(crate::rules::casts::descriptors());
        descriptors.extend(crate::rules::filter_closure::descriptors());
        descriptors.extend(crate::rules::imports::descriptors());
        descriptors.extend(crate::rules::formatting::descriptors());
        descriptors.extend(crate::rules::logging::descriptors());
        descriptors.extend(crate::rules::logging::logger_descriptors());
        descriptors.extend(crate::rules::braces::descriptors());
        descriptors.extend(crate::rules::convention::descriptors());
        descriptors.extend(crate::rules::convention::more_descriptors());
        descriptors.extend(crate::rules::convention::extra_descriptors());
        descriptors.extend(crate::rules::convention_extra::descriptors());
        descriptors.extend(crate::rules::unused::descriptors());
        descriptors.extend(crate::rules::naming::descriptors());
        descriptors.extend(crate::rules::security::descriptors());
        descriptors.extend(crate::rules::jdbc::descriptors());
        descriptors.extend(crate::rules::junit::descriptors());
        descriptors.extend(crate::rules::comments::descriptors());
        descriptors.extend(crate::rules::unnecessary::descriptors());
        descriptors.extend(crate::rules::delegation::descriptors());
        descriptors.extend(crate::rules::design::design_descriptors());
        descriptors.extend(crate::rules::design::exception_descriptors());
        descriptors.extend(crate::rules::misc::concurrency_descriptors());
        descriptors.extend(crate::rules::misc::misc_descriptors());
        descriptors.extend(crate::rules::serialization::descriptors());
        descriptors.extend(crate::rules::dry::descriptors());
        descriptors.extend(crate::rules::generic::descriptors());
        descriptors.extend(crate::rules::groovyism::descriptors());
        descriptors.extend(crate::rules::size::descriptors());
        descriptors.extend(crate::rules::enhanced::descriptors());
        descriptors.extend(crate::rules::enum_literals::descriptors());
        descriptors.extend(crate::rules::i18n::descriptors());

        Self { descriptors }
    }

    /// Returns all known descriptors.
    #[must_use]
    pub fn descriptors(&self) -> &[RuleDescriptor] {
        &self.descriptors
    }

    /// Finds a rule by canonical name or by its `CodeNarc` class name.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&RuleDescriptor> {
        self.find_name(id).or_else(|| self.find_codenarc_class(id))
    }

    /// Finds a rule by canonical name.
    #[must_use]
    pub fn find_name(&self, name: &str) -> Option<&RuleDescriptor> {
        self.descriptors
            .iter()
            .find(|descriptor| descriptor.meta.name == name)
    }

    /// Finds a rule by its `CodeNarc` class name.
    #[must_use]
    pub fn find_codenarc_class(&self, class_name: &str) -> Option<&RuleDescriptor> {
        self.descriptors
            .iter()
            .find(|descriptor| descriptor.meta.codenarc_class == class_name)
    }
}

pub(crate) fn descriptor(meta: RuleMeta, factory: fn() -> RuleInstanceImpl) -> RuleDescriptor {
    RuleDescriptor { meta, factory }
}
