//! Builds the project-wide declaration index before the rule pass.
//!
//! Rules that compare one file with the rest of the project (`EnumLiteral`,
//! `I18nText`) cannot see declarations collected by the per-file pass in time:
//! the index has to exist before the first file is linted. This pass reads every
//! file in scope, skips the ones whose text cannot contribute (a file without
//! `enum` declares no enum; a file without `I18nText` declares no contract),
//! parses the rest and projects their declaration symbols.
//!
//! The skipped files are still parsed by the main pass; the filter only decides
//! who pays for a second parse.
//!
//! The index file carries the newest source mtime it saw, so a second run with no
//! source changes can skip the scan entirely instead of re-reading the tree.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use groovylint_semantics::{FileSymbols, ProjectIndex, ProjectIndexNeeds, collect, module_for};
use groovylint_syntax::parser::parse;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// On-disk format version; bump it when the index layout changes.
const INDEX_FILE_VERSION: u32 = 1;

/// The index plus the freshness stamp that makes rebuilding optional.
#[derive(Debug, Deserialize, Serialize)]
struct IndexFile {
    version: u32,
    /// Newest source mtime (nanoseconds since the epoch) at build time.
    newest_source_mtime: u128,
    index: ProjectIndex,
}

/// Writes the index atomically, with the newest source mtime it was built from.
pub(crate) fn write_index(
    index: &ProjectIndex,
    path: &Path,
    newest_source_mtime: u128,
) -> Result<()> {
    let file = IndexFile {
        version: INDEX_FILE_VERSION,
        newest_source_mtime,
        index: index.clone(),
    };
    let bytes = serde_json::to_vec(&file).context("failed to serialize the project index")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, &bytes)
        .with_context(|| format!("failed to write {}", temporary.display()))?;
    fs::rename(&temporary, path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
    // A tiny sidecar keeps the freshness check from parsing the whole index.
    fs::write(
        stamp_path(path),
        format!("{INDEX_FILE_VERSION} {newest_source_mtime}\n"),
    )
    .with_context(|| format!("failed to write the stamp for {}", path.display()))?;
    Ok(())
}

/// Sidecar file holding `version mtime`, read by [`is_fresh`].
fn stamp_path(path: &Path) -> PathBuf {
    let name = path.file_name().map_or_else(
        || "project-index".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    path.with_file_name(format!("{name}.stamp"))
}

/// Reads an index file, accepting a plain index written by an older groovylint.
pub(crate) fn read_index(path: &Path) -> Result<ProjectIndex> {
    let bytes = fs::read(path)
        .with_context(|| format!("failed to read project index {}", path.display()))?;
    if let Ok(file) = serde_json::from_slice::<IndexFile>(&bytes)
        && file.version == INDEX_FILE_VERSION
    {
        return Ok(file.index);
    }
    serde_json::from_slice(&bytes)
        .with_context(|| format!("failed to parse project index {}", path.display()))
}

/// Returns whether `path` already holds an index built from this source tree.
#[must_use]
pub(crate) fn is_fresh(path: &Path, newest_source_mtime: u128) -> bool {
    let Ok(text) = fs::read_to_string(stamp_path(path)) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let version = parts.next().and_then(|value| value.parse::<u32>().ok());
    let mtime = parts.next().and_then(|value| value.parse::<u128>().ok());
    version == Some(INDEX_FILE_VERSION) && mtime.is_some_and(|mtime| mtime >= newest_source_mtime)
}

/// Newest modification time among the given files, in nanoseconds since the
/// epoch. Nanoseconds, not seconds: an edit right after an index build must still
/// invalidate it.
#[must_use]
pub(crate) fn newest_mtime(files: &[PathBuf]) -> u128 {
    files
        .par_iter()
        .filter_map(|path| fs::metadata(path).ok())
        .filter_map(|metadata| metadata.modified().ok())
        .filter_map(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .max()
        .unwrap_or(0)
}

/// A built index and how many files contributed to it.
pub(crate) struct Indexed {
    /// The project index.
    pub index: ProjectIndex,
    /// Number of files that actually declared something the index needed.
    pub files: usize,
}

/// Builds the requested indexes from the files in scope.
pub(crate) fn build(
    pool: &rayon::ThreadPool,
    files: &[PathBuf],
    root: &Path,
    needs: ProjectIndexNeeds,
) -> Indexed {
    let collected: Vec<Scanned> = pool.install(|| {
        files
            .par_iter()
            .map(|path| scan_file(path, root, needs))
            .collect()
    });
    let mut symbols = Vec::new();
    let mut modules = BTreeMap::new();
    for scanned in collected {
        modules.insert(scanned.path.clone(), scanned.module.clone());
        if let Some(file_symbols) = scanned.symbols {
            symbols.push(file_symbols);
        }
    }
    let files = symbols.len();
    let index = ProjectIndex::from_parts(&symbols, modules, needs);
    Indexed { index, files }
}

/// Builds the class/inheritance index for `selected` and their ancestors.
///
/// Parsing every file would double the cost of a run, so only the selected files
/// and the files that declare their supertypes are read. A supertype outside the
/// project (a library class) has no file, so the chain stops there.
pub(crate) fn build_types(
    pool: &rayon::ThreadPool,
    all_files: &[PathBuf],
    selected: &[PathBuf],
    root: &Path,
) -> groovylint_semantics::TypeIndex {
    use std::collections::BTreeSet;

    let paths = groovylint_semantics::PathIndex::build(all_files);
    let mut index = groovylint_semantics::TypeIndex::default();
    let mut queued: BTreeSet<PathBuf> = selected.iter().cloned().collect();
    let mut queue: Vec<PathBuf> = selected.to_vec();
    while !queue.is_empty() {
        let batch = std::mem::take(&mut queue);
        let parsed: Vec<FileSymbols> = pool.install(|| {
            batch
                .par_iter()
                .filter_map(|path| parse_symbols(path, root))
                .collect()
        });
        for file in &parsed {
            for class in &file.classes {
                for written in class.extends.iter().chain(&class.implements) {
                    let Some(fqn) = groovylint_semantics::resolve_type(written, file, &paths)
                    else {
                        continue;
                    };
                    let Some(path) = paths.file_of(&fqn) else {
                        continue;
                    };
                    let path = path.to_path_buf();
                    if queued.insert(path.clone()) {
                        queue.push(path);
                    }
                }
            }
        }
        for file in parsed {
            index.insert_file(&file, &paths);
        }
    }
    index
}

fn parse_symbols(path: &Path, root: &Path) -> Option<FileSymbols> {
    let text = fs::read_to_string(path).ok()?;
    let parsed = parse(&text).ok()?;
    let module = module_for(path, root);
    Some(collect(path, &module, &parsed.script).symbols())
}

/// One scanned file: its module always, its declarations only when it can
/// contribute to the index.
struct Scanned {
    path: PathBuf,
    module: String,
    symbols: Option<FileSymbols>,
}

fn scan_file(path: &Path, root: &Path, needs: ProjectIndexNeeds) -> Scanned {
    let module = module_for(path, root);
    let mut scanned = Scanned {
        path: path.to_path_buf(),
        module: module.clone(),
        symbols: None,
    };
    let Ok(text) = fs::read_to_string(path) else {
        return scanned;
    };
    if !needs.may_contain(&text) {
        return scanned;
    }
    let Ok(parsed) = parse(&text) else {
        return scanned;
    };
    scanned.symbols = Some(collect(path, &module, &parsed.script).symbols());
    scanned
}
