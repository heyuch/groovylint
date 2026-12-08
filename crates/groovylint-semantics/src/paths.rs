//! Source-layout index: file path ↔ declared type, without reading or parsing.
//!
//! A changed-file run only needs declarations for the types the changed files
//! actually mention. Resolving those by walking the build tree once is far
//! cheaper than parsing every source file: the layout is `src/<source set>/groovy/
//! <package path>/<Class>.groovy`, so `com.acme.order.OrderDO` maps to
//! `.../com/acme/order/OrderDO.groovy` by string surgery alone.
//!
//! The index is intentionally a *path* index. It says where a type is expected to
//! live, not that it is declared there: a file whose name differs from its class
//! (Groovy allows several top-level classes per file) is invisible to it. Callers
//! that need certainty parse the package directory, which this index can list.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// A path-only index of the project's source files.
#[derive(Clone, Debug, Default)]
pub struct PathIndex {
    /// Declared type name → the files that would declare it.
    by_fqn: BTreeMap<String, Vec<PathBuf>>,
    /// Package → the files under that package directory (not subpackages).
    by_package: BTreeMap<String, Vec<PathBuf>>,
    /// File → the package its path implies.
    package_of: BTreeMap<PathBuf, String>,
}

impl PathIndex {
    /// Builds the index from a list of candidate source files.
    ///
    /// Files outside a `src/<main|test>/<groovy|java>/` source root are ignored,
    /// so build scripts and resources cost nothing.
    #[must_use]
    pub fn build(files: &[PathBuf]) -> Self {
        let mut index = Self::default();
        for path in files {
            let Some(layout) = source_layout(path) else {
                continue;
            };
            let fqn = if layout.package.is_empty() {
                layout.stem.clone()
            } else {
                format!("{}.{}", layout.package, layout.stem)
            };
            index.by_fqn.entry(fqn).or_default().push(path.clone());
            index
                .by_package
                .entry(layout.package.clone())
                .or_default()
                .push(path.clone());
            index.package_of.insert(path.clone(), layout.package);
        }
        index
    }

    /// Returns the file expected to declare `fqn`, when that is unambiguous.
    ///
    /// A main-source file wins over a test-source file with the same name. Two
    /// files in the same source set are left ambiguous on purpose: picking one
    /// would silently resolve an import to the wrong class.
    #[must_use]
    pub fn file_of(&self, fqn: &str) -> Option<&Path> {
        let paths = self.by_fqn.get(fqn)?;
        let mut main = paths.iter().filter(|path| !is_test_source(path));
        let first = main.next()?;
        if main.next().is_some() {
            return None;
        }
        Some(first)
    }

    /// Returns the files in a package directory.
    #[must_use]
    pub fn files_in_package(&self, package: &str) -> &[PathBuf] {
        self.by_package.get(package).map_or(&[], Vec::as_slice)
    }

    /// Returns the unique FQN whose simple name is `name`, if exactly one exists.
    #[must_use]
    pub fn unique_simple_name(&self, name: &str) -> Option<&str> {
        let mut found = None;
        for fqn in self.by_fqn.keys() {
            if fqn.rsplit('.').next() == Some(name) {
                if found.is_some() {
                    return None;
                }
                found = Some(fqn.as_str());
            }
        }
        found
    }

    /// Returns the package a source file belongs to.
    #[must_use]
    pub fn package_of(&self, path: &Path) -> Option<&str> {
        self.package_of.get(path).map(String::as_str)
    }

    /// Returns the number of indexed files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.package_of.len()
    }

    /// Returns whether the index is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.package_of.is_empty()
    }
}

struct Layout {
    package: String,
    stem: String,
}

/// Splits `…/src/<source set>/<language>/<package…>/<Stem>.<ext>` into its parts.
fn source_layout(path: &Path) -> Option<Layout> {
    let extension = path.extension()?.to_str()?;
    if extension != "groovy" && extension != "java" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_string();
    let components: Vec<&str> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect();
    let src = components.iter().position(|part| *part == "src")?;
    let source_set = components.get(src + 1)?;
    if !matches!(*source_set, "main" | "test") {
        return None;
    }
    let language = components.get(src + 2)?;
    if !matches!(*language, "groovy" | "java") {
        return None;
    }
    let package_parts = components.get(src + 3..components.len() - 1)?;
    Some(Layout {
        package: package_parts.join("."),
        stem,
    })
}

/// Returns whether a path belongs to a test source root.
fn is_test_source(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "test")
        && path.to_string_lossy().contains("/src/test/")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::PathIndex;

    fn index() -> PathIndex {
        let files: Vec<PathBuf> = [
            "claim/claim-domain/src/main/groovy/com/acme/claim/OrderDO.groovy",
            "claim/claim-domain/src/test/groovy/com/acme/claim/OrderDO.groovy",
            "claim/claim-domain/src/main/groovy/com/acme/claim/Beans.groovy",
            "claim/claim-domain/build.gradle",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        PathIndex::build(&files)
    }

    #[test]
    fn maps_a_fully_qualified_name_to_its_source_file() {
        let index = index();
        assert_eq!(
            index.file_of("com.acme.claim.OrderDO"),
            Some(Path::new(
                "claim/claim-domain/src/main/groovy/com/acme/claim/OrderDO.groovy"
            ))
        );
    }

    #[test]
    fn prefers_main_sources_over_test_sources() {
        let index = index();
        let resolved = index.file_of("com.acme.claim.OrderDO").expect("resolved");
        assert!(resolved.to_string_lossy().contains("/src/main/"));
    }

    #[test]
    fn leaves_two_main_declarations_ambiguous() {
        let index = PathIndex::build(&[
            PathBuf::from("a/src/main/groovy/com/acme/Foo.groovy"),
            PathBuf::from("b/src/main/groovy/com/acme/Foo.groovy"),
        ]);
        assert_eq!(index.file_of("com.acme.Foo"), None);
    }

    #[test]
    fn lists_a_package_directory_and_ignores_build_files() {
        let index = index();
        assert_eq!(index.files_in_package("com.acme.claim").len(), 3);
        assert_eq!(
            index.package_of(Path::new(
                "claim/claim-domain/src/main/groovy/com/acme/claim/OrderDO.groovy"
            )),
            Some("com.acme.claim")
        );
        assert!(index.file_of("claim-domain.build").is_none());
    }
}
