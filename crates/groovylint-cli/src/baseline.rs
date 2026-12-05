//! Debt baseline: stable fingerprints, JSONL persistence, and the CI ratchet.
//!
//! Line and column are deliberately absent from a fingerprint. The baseline is a
//! debt ledger, not a set of suppressed source ranges.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

/// One stable finding identity.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct Fingerprint {
    pub kind: String,
    pub rule: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Fingerprint {
    /// A finding keyed by analyzer kind, rule, path, and semantic detail.
    #[must_use]
    pub fn new(kind: &str, rule: &str, path: &str, detail: &str) -> Self {
        Self {
            kind: kind.to_string(),
            rule: rule.to_string(),
            path: Some(path.to_string()),
            site: None,
            detail: Some(detail.to_string()),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct Record {
    version: u32,
    #[serde(flatten)]
    fingerprint: Fingerprint,
    count: usize,
}

/// A loaded debt baseline.
#[derive(Clone, Debug, Default)]
pub struct Baseline {
    entries: BTreeMap<Fingerprint, usize>,
}

impl Baseline {
    /// Loads a JSONL baseline. A missing file is an error; use [`Baseline::default`]
    /// for an intentionally empty baseline.
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read baseline {}", path.display()))?;
        Self::parse(&text, &path.display().to_string())
    }

    /// Parses a baseline from JSONL text.
    pub fn parse(text: &str, label: &str) -> Result<Self> {
        let mut entries = BTreeMap::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let record: Record = serde_json::from_str(line)
                .with_context(|| format!("invalid baseline record at {label}:{}", index + 1))?;
            if record.version != VERSION {
                bail!(
                    "unsupported baseline version {} at {label}:{}; expected {}",
                    record.version,
                    index + 1,
                    VERSION
                );
            }
            if record.count == 0 {
                bail!("baseline count must be positive at {label}:{}", index + 1);
            }
            *entries.entry(record.fingerprint).or_insert(0) += record.count;
        }
        Ok(Self { entries })
    }

    /// Persists the baseline in deterministic order.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let mut output = String::new();
        for (fingerprint, count) in &self.entries {
            let record = Record {
                version: VERSION,
                fingerprint: fingerprint.clone(),
                count: *count,
            };
            output.push_str(&serde_json::to_string(&record)?);
            output.push('\n');
        }
        fs::write(path, output)
            .with_context(|| format!("failed to write baseline {}", path.display()))?;
        Ok(())
    }

    /// Adds one occurrence of a fingerprint.
    pub fn insert(&mut self, fingerprint: Fingerprint) -> usize {
        let count = self.entries.entry(fingerprint).or_insert(0);
        *count += 1;
        *count
    }

    /// Returns the accepted count for a fingerprint.
    #[must_use]
    pub fn count(&self, fingerprint: &Fingerprint) -> usize {
        self.entries.get(fingerprint).copied().unwrap_or(0)
    }

    /// Number of accepted occurrences.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.values().sum()
    }

    /// Drops stale entries and lowers counts to the current findings.
    ///
    /// This may only shrink the ledger. The caller is responsible for rejecting
    /// new fingerprints before calling this.
    #[must_use]
    pub fn pruned_to(&self, current: &Baseline) -> Self {
        let entries = current
            .entries
            .iter()
            .filter_map(|(fingerprint, count)| {
                let accepted = (*count).min(self.count(fingerprint));
                (accepted > 0).then(|| (fingerprint.clone(), accepted))
            })
            .collect();
        Self { entries }
    }

    /// Checks that `current` does not add a key or increase a count over `base`.
    pub fn verify_not_grown(base: &Baseline, current: &Baseline) -> Result<()> {
        let mut errors = Vec::new();
        for (fingerprint, count) in &current.entries {
            let base_count = base.count(fingerprint);
            if base_count == 0 {
                errors.push(format!(
                    "new baseline entry: {} `{}`{}",
                    fingerprint.kind,
                    fingerprint.rule,
                    fingerprint
                        .path
                        .as_deref()
                        .map_or_else(String::new, |path| format!(" in {path}"))
                ));
            } else if *count > base_count {
                errors.push(format!(
                    "baseline count grew for {} `{}`{}: {} -> {}",
                    fingerprint.kind,
                    fingerprint.rule,
                    fingerprint
                        .path
                        .as_deref()
                        .map_or_else(String::new, |path| format!(" in {path}")),
                    base_count,
                    count
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            bail!("baseline verification failed:\n{}", errors.join("\n"));
        }
    }

    /// Stale occurrences restricted to a changed-file scope.
    #[must_use]
    pub fn stale_count_scoped(
        &self,
        current: &BTreeMap<Fingerprint, usize>,
        scope: Option<&std::collections::BTreeSet<String>>,
    ) -> usize {
        self.entries
            .iter()
            .filter(|(fingerprint, _)| {
                scope.is_none_or(|scope| {
                    fingerprint
                        .path
                        .as_ref()
                        .is_some_and(|path| scope.contains(path))
                })
            })
            .map(|(fingerprint, count)| {
                count.saturating_sub(current.get(fingerprint).copied().unwrap_or(0))
            })
            .sum()
    }
}

/// Result of filtering findings through a baseline.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FilterStats {
    /// Findings accepted by the baseline.
    pub matched: usize,
    /// Findings not covered by the baseline.
    pub new: usize,
    /// Accepted occurrences that no longer occur.
    pub stale: usize,
}

/// A finding paired with its stable fingerprint.
pub struct Item<T> {
    pub fingerprint: Fingerprint,
    pub value: T,
}

/// Filters findings, restricting stale accounting to `scope` when supplied.
///
/// In changed-files mode the unchanged baseline entries are not evaluated, so they
/// must not be reported as stale debt.
#[must_use]
pub fn filter_keep_scoped<T>(
    baseline: &Baseline,
    items: Vec<Item<T>>,
    scope: Option<&std::collections::BTreeSet<String>>,
) -> (Vec<T>, Vec<T>, FilterStats) {
    let mut current: BTreeMap<Fingerprint, usize> = BTreeMap::new();
    for item in &items {
        *current.entry(item.fingerprint.clone()).or_insert(0) += 1;
    }
    let mut remaining = current
        .iter()
        .map(|(fingerprint, count)| (fingerprint.clone(), baseline.count(fingerprint).min(*count)))
        .collect::<BTreeMap<_, _>>();
    let mut stats = FilterStats {
        stale: baseline.stale_count_scoped(&current, scope),
        ..FilterStats::default()
    };
    let mut new = Vec::new();
    let mut accepted = Vec::new();
    for item in items {
        let is_accepted = remaining.get_mut(&item.fingerprint).is_some_and(|count| {
            if *count > 0 {
                *count -= 1;
                stats.matched += 1;
                true
            } else {
                false
            }
        });
        if is_accepted {
            accepted.push(item.value);
        } else {
            stats.new += 1;
            new.push(item.value);
        }
    }
    (new, accepted, stats)
}

#[cfg(test)]
mod tests {
    use super::{Baseline, Fingerprint, Item, filter_keep_scoped};

    fn item<'a>(rule: &str, detail: &'a str) -> Item<&'a str> {
        Item {
            fingerprint: Fingerprint::new("lint", rule, "a.groovy", detail),
            value: detail,
        }
    }

    #[test]
    fn filters_up_to_count_and_reports_extra_as_new() {
        let mut baseline = Baseline::default();
        baseline.insert(Fingerprint::new("lint", "R", "a.groovy", "x"));
        let (new, _accepted, stats) =
            filter_keep_scoped(&baseline, vec![item("R", "x"), item("R", "x")], None);
        assert_eq!(new, vec!["x"]);
        assert_eq!(stats.matched, 1);
        assert_eq!(stats.new, 1);
        assert_eq!(stats.stale, 0);
    }

    #[test]
    fn reports_stale_entries() {
        let mut baseline = Baseline::default();
        baseline.insert(Fingerprint::new("lint", "R", "a.groovy", "x"));
        let (new, _accepted, stats) = filter_keep_scoped::<()>(&baseline, Vec::new(), None);
        assert_eq!(new.len(), 0);
        assert_eq!(stats.stale, 1);
    }

    #[test]
    fn verify_rejects_growth_but_allows_shrink() {
        let mut base = Baseline::default();
        base.insert(Fingerprint::new("lint", "R", "a.groovy", "x"));
        let mut current = base.clone();
        assert!(Baseline::verify_not_grown(&base, &current).is_ok());
        current.insert(Fingerprint::new("lint", "R", "a.groovy", "x"));
        assert!(Baseline::verify_not_grown(&base, &current).is_err());
    }
}
