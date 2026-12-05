//! Persistent declaration-symbol cache for architecture analysis.
//!
//! The cache stores pure `FileSymbols`, not resolved project state. It is safe to
//! reuse across runs because resolution is rebuilt by `Project::from_parts`.
//!
//! The changed-files set is the invalidation signal for source changes. A full run
//! always re-parses and replaces the cache; a changed run re-parses selected files
//! and reuses the other entries.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use groovylint_arch::FileSymbols;
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 1;
const FILE_NAME: &str = "symbols-v1.json";

#[derive(Debug, Deserialize, Serialize)]
struct CacheFile {
    version: u32,
    symbols: Vec<FileSymbols>,
}

/// A cache rooted in a user-selected directory.
#[derive(Clone, Debug)]
pub struct SymbolCache {
    root: PathBuf,
}

impl SymbolCache {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self) -> PathBuf {
        self.root.join(FILE_NAME)
    }

    /// Loads cached symbols. Missing, corrupt, or version-mismatched files are
    /// treated as a cache miss, not as a fatal error.
    #[must_use]
    pub fn load(&self) -> BTreeMap<PathBuf, FileSymbols> {
        let path = self.path();
        let Ok(text) = fs::read_to_string(&path) else {
            return BTreeMap::new();
        };
        let Ok(file) = serde_json::from_str::<CacheFile>(&text) else {
            eprintln!("warning: ignoring corrupt symbol cache {}", path.display());
            return BTreeMap::new();
        };
        if file.version != CACHE_VERSION {
            return BTreeMap::new();
        }
        file.symbols
            .into_iter()
            .map(|symbols| (symbols.path.clone(), symbols))
            .collect()
    }

    /// Writes the cache atomically.
    pub fn save(&self, symbols: Vec<FileSymbols>) -> Result<()> {
        fs::create_dir_all(&self.root)
            .with_context(|| format!("failed to create cache {}", self.root.display()))?;
        let file = CacheFile {
            version: CACHE_VERSION,
            symbols,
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
