//! Chooses the files a changed-mode architecture run needs.
//!
//! A changed run cannot answer "which module owns this type?" from the changed
//! files alone. Parsing the whole project is one answer; parsing only what the
//! changed files reference is another, and on a real branch it is two orders of
//! magnitude smaller (49 changed files → ~1.7k referenced files of 25k).
//!
//! The closure is one hop: the imports of the changed files, the packages they
//! name, and the packages the changed files live in. Imports of those files are
//! not followed — that would pull in the project again.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use groovylint_semantics::PathIndex;
use groovylint_syntax::parser::parse;

/// Returns the files referenced by `selected`, one hop out.
///
/// Explicit imports resolve by path first (no parsing). When the path index
/// cannot place a fully-qualified name — Groovy allows several top-level classes
/// in one file — the import's package directory is included instead, and that
/// directory is parsed by the caller. External imports resolve to nothing and
/// cost nothing.
#[must_use]
pub(crate) fn closure(selected: &[PathBuf], index: &PathIndex) -> Vec<PathBuf> {
    let mut packages: BTreeSet<String> = BTreeSet::new();
    let mut files: BTreeSet<PathBuf> = BTreeSet::new();

    for path in selected {
        if let Some(package) = index.package_of(path) {
            packages.insert(package.to_string());
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let Ok(parsed) = parse(&text) else {
            continue;
        };

        for import in &parsed.script.imports {
            // A static import names `owner.Member` (or `owner.*`); the owner is
            // the type that has to be placed.
            let target = if import.is_static {
                import
                    .path
                    .rsplit_once('.')
                    .map(|(owner, _)| owner.to_string())
            } else {
                Some(import.path.clone())
            };
            let Some(target) = target else {
                continue;
            };
            if let Some(package) = target.strip_suffix(".*") {
                packages.insert(package.to_string());
                continue;
            }
            if let Some(file) = index.file_of(&target) {
                files.insert(file.to_path_buf());
                continue;
            }
            if let Some((package, _)) = target.rsplit_once('.') {
                packages.insert(package.to_string());
            }
        }
    }

    for package in &packages {
        for file in index.files_in_package(package) {
            files.insert(file.clone());
        }
    }

    let selected: BTreeSet<&PathBuf> = selected.iter().collect();
    let mut closure: Vec<PathBuf> = files
        .into_iter()
        .filter(|file| !selected.contains(file))
        .collect();
    closure.sort();
    closure
}
