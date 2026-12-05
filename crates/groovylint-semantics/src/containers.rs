//! Container-span queries shared by formatting and layout rules.

use groovylint_core::Span;

use crate::facts::FileFacts;

/// Source spans of list and map literals.
#[derive(Clone, Debug, Default)]
pub struct ContainerIndex {
    collections: Vec<Span>,
}

impl ContainerIndex {
    /// Builds an index from collected file facts.
    #[must_use]
    pub fn from_facts(facts: &FileFacts) -> Self {
        Self {
            collections: facts.collections.clone(),
        }
    }

    /// Builds an index from explicit spans.
    #[must_use]
    pub fn from_spans(collections: Vec<Span>) -> Self {
        Self { collections }
    }

    /// Returns whether `offset` lies inside a list or map literal.
    #[must_use]
    pub fn contains(&self, offset: usize) -> bool {
        self.collections
            .iter()
            .any(|span| span.start <= offset && offset < span.end)
    }

    /// Returns whether `offset` is inside a list/map that starts on another line.
    #[must_use]
    pub fn is_continuation(&self, offset: usize, line_start: usize) -> bool {
        self.collections
            .iter()
            .any(|span| span.start <= offset && offset < span.end && span.start < line_start)
    }
}
