//! What changed in each version. The same file feeds the signed update manifest (sign.py).
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Entry {
    version: semver::Version,
    notes: Vec<String>,
}

fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/changelog.json")).expect("Embedded changelog")
    })
}

/// Notes of every version after `seen`, newest first. Launchers before 1.1 recorded nothing.
pub fn since(seen: &str) -> Vec<String> {
    let seen = semver::Version::parse(seen).unwrap_or(semver::Version::new(1, 0, 0));
    entries()
        .iter()
        .filter(|e| e.version > seen)
        .flat_map(|e| e.notes.iter().cloned())
        .collect()
}

/// Notes of the newest version.
pub fn latest() -> Vec<String> {
    entries().first().map_or(vec![], |e| e.notes.clone())
}

#[test]
fn changelog_covers_this_version() {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    assert_eq!(entries()[0].version, current);
    assert!(entries().windows(2).all(|w| w[0].version > w[1].version));
    assert!(entries().iter().all(|e| !e.notes.is_empty()));
    assert_eq!(since(""), since("1.0.0"));
    assert_eq!(
        since("0.9.0").len(),
        entries().iter().map(|e| e.notes.len()).sum::<usize>()
    );
    assert!(since(env!("CARGO_PKG_VERSION")).is_empty() && !latest().is_empty());
}
