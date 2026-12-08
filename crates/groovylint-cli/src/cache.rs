//! Persistent declaration/reference cache for architecture analysis.
//!
//! The cache stores pure per-file facts, not resolved project state. A changed
//! run re-parses selected files and reuses the cached symbols and references for
//! the rest, so the project graph is still complete.
//!
//! Entries carry a cheap metadata fingerprint (size + mtime) so a stale cache
//! entry is rejected without reading the file. The changed-file set remains the
//! authoritative invalidation signal for selected files.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use groovylint_arch::{FileReferences, FileSymbols};
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 8;
const FILE_NAME: &str = "facts-v8.json";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub symbol_hits: usize,
    pub reference_hits: usize,
    pub misses: usize,
    pub invalidated: usize,
    pub saved_symbols: usize,
    pub saved_references: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Stamp {
    size: u64,
    modified: u64,
    modified_nanos: u32,
}

#[derive(Debug, Deserialize, Serialize)]
struct CacheFile {
    version: u32,
    symbols: Vec<FileSymbols>,
    references: Vec<FileReferences>,
    stamps: BTreeMap<PathBuf, Stamp>,
}

/// A cache rooted in a user-selected directory.
#[derive(Clone, Debug)]
pub struct FactCache {
    root: PathBuf,
}

/// Cached facts for one project.
#[derive(Debug, Default)]
pub struct CachedFacts {
    pub symbols: BTreeMap<PathBuf, FileSymbols>,
    pub references: BTreeMap<PathBuf, FileReferences>,
    pub stats: CacheStats,
}

impl FactCache {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self) -> PathBuf {
        self.root.join(FILE_NAME)
    }

    /// Loads cached facts and drops entries whose file metadata changed.
    #[must_use]
    pub fn load(&self) -> CachedFacts {
        let path = self.path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    eprintln!(
                        "warning: failed to read fact cache {}: {error}",
                        path.display()
                    );
                }
                return CachedFacts::default();
            }
        };
        let Ok(file) = serde_json::from_str::<CacheFile>(&text) else {
            eprintln!("warning: ignoring corrupt fact cache {}", path.display());
            return CachedFacts::default();
        };
        if file.version != CACHE_VERSION {
            return CachedFacts::default();
        }
        let mut facts = CachedFacts::default();
        for symbols in file.symbols {
            if stamp_matches(&symbols.path, file.stamps.get(&symbols.path)) {
                facts.symbols.insert(symbols.path.clone(), symbols);
                facts.stats.symbol_hits += 1;
            } else {
                facts.stats.invalidated += 1;
            }
        }
        for references in file.references {
            if stamp_matches(&references.path, file.stamps.get(&references.path)) {
                facts.references.insert(references.path.clone(), references);
                facts.stats.reference_hits += 1;
            } else {
                facts.stats.invalidated += 1;
            }
        }
        facts
    }

    /// Writes the cache atomically, pruning entries for files no longer present.
    pub fn save(
        &self,
        symbols: Vec<FileSymbols>,
        references: Vec<FileReferences>,
    ) -> Result<CacheStats> {
        fs::create_dir_all(&self.root)
            .with_context(|| format!("failed to create cache {}", self.root.display()))?;
        let stamps = symbols
            .iter()
            .filter_map(|symbols| stamp(&symbols.path).map(|stamp| (symbols.path.clone(), stamp)))
            .collect::<BTreeMap<_, _>>();
        let stats = CacheStats {
            saved_symbols: symbols.len(),
            saved_references: references.len(),
            ..CacheStats::default()
        };
        let file = CacheFile {
            version: CACHE_VERSION,
            symbols,
            references,
            stamps,
        };
        let text = serde_json::to_string(&file)?;
        let path = self.path();
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text)
            .with_context(|| format!("failed to write cache {}", temporary.display()))?;
        fs::rename(&temporary, &path)
            .with_context(|| format!("failed to replace cache {}", path.display()))?;
        Ok(stats)
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let duration = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(Stamp {
        size: metadata.len(),
        modified: duration.as_secs(),
        modified_nanos: duration.subsec_nanos(),
    })
}

fn stamp_matches(path: &Path, expected: Option<&Stamp>) -> bool {
    expected.is_some_and(|expected| stamp(path).is_some_and(|actual| actual == *expected))
}

/// Ensures the cache directory path is normalized when possible.
#[must_use]
pub fn normalize_dir(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
