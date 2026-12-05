//! Persistent declaration/reference cache for architecture analysis.
//!
//! The cache stores pure per-file facts, not resolved project state. A changed
//! run re-parses selected files and reuses the cached symbols and references for
//! the rest, so the project graph is still complete.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use groovylint_arch::{FileReferences, FileSymbols};
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 2;
const FILE_NAME: &str = "facts-v2.json";

#[derive(Debug, Deserialize, Serialize)]
struct CacheFile {
    version: u32,
    symbols: Vec<FileSymbols>,
    references: Vec<FileReferences>,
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
}

impl FactCache {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self) -> PathBuf {
        self.root.join(FILE_NAME)
    }

    /// Loads cached facts. Missing, corrupt, or version-mismatched files are a
    /// cache miss, not a fatal error.
    #[must_use]
    pub fn load(&self) -> CachedFacts {
        let path = self.path();
        let Ok(text) = fs::read_to_string(&path) else {
            return CachedFacts::default();
        };
        let Ok(file) = serde_json::from_str::<CacheFile>(&text) else {
            eprintln!("warning: ignoring corrupt fact cache {}", path.display());
            return CachedFacts::default();
        };
        if file.version != CACHE_VERSION {
            return CachedFacts::default();
        }
        CachedFacts {
            symbols: file
                .symbols
                .into_iter()
                .map(|symbols| (symbols.path.clone(), symbols))
                .collect(),
            references: file
                .references
                .into_iter()
                .map(|references| (references.path.clone(), references))
                .collect(),
        }
    }

    /// Writes the cache atomically.
    pub fn save(&self, symbols: Vec<FileSymbols>, references: Vec<FileReferences>) -> Result<()> {
        fs::create_dir_all(&self.root)
            .with_context(|| format!("failed to create cache {}", self.root.display()))?;
        let file = CacheFile {
            version: CACHE_VERSION,
            symbols,
            references,
        };
        let text = serde_json::to_string(&file)?;
        let path = self.path();
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text)
            .with_context(|| format!("failed to write cache {}", temporary.display()))?;
        fs::rename(&temporary, &path)
            .with_context(|| format!("failed to replace cache {}", path.display()))?;
        Ok(())
    }
}

/// Ensures the cache directory path is normalized when possible.
#[must_use]
pub fn normalize_dir(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
