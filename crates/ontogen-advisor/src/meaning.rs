use crate::governance::{SpecConflict, detect_spec_conflicts};
use crate::specs::{SpecAuthority, SpecificationIndex};
use std::{collections::BTreeMap, path::Path};

fn claims(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut scope = String::new();
    for line in text.lines() {
        let s = line.trim().trim_end_matches('.').to_lowercase();
        if let Some(v) = s.strip_prefix("scope:") {
            scope = v.trim().to_string();
            continue;
        }
        let s = s
            .replace("must equal", "=")
            .replace("shall equal", "=")
            .replace("must be", "=")
            .replace("shall be", "=")
            .replace(" is ", "=");
        if let Some((key, value)) = s.split_once('=') {
            let norm = |v: &str| v.split_whitespace().collect::<Vec<_>>().join(" ");
            let v = norm(value);
            let v = v.parse::<i64>().map(|n| n.to_string()).unwrap_or(v);
            map.insert(format!("{}|{}", scope, norm(key)), v);
        }
    }
    map
}
pub fn conflicts(root: &Path, index: &SpecificationIndex) -> Vec<SpecConflict> {
    let docs: Vec<_> = index
        .entries
        .iter()
        .filter(|e| {
            e.authority == SpecAuthority::Approved
                && matches!(e.kind.as_str(), "prd" | "trd" | "sdd" | "roadmap")
        })
        .filter_map(|e| {
            std::fs::read_to_string(root.join(&e.path))
                .ok()
                .map(|t| (e, claims(&t)))
        })
        .collect();
    let mut result = vec![];
    for (i, (a, x)) in docs.iter().enumerate() {
        for (b, y) in &docs[i + 1..] {
            if a.kind != b.kind || a.content_hash == b.content_hash {
                continue;
            }
            if let Some((k, _)) = x
                .iter()
                .find(|(k, v)| y.get(*k).is_some_and(|other| other != *v))
            {
                let pair = SpecificationIndex {
                    schema_version: index.schema_version.clone(),
                    entries: vec![(*a).clone(), (*b).clone()],
                };
                for mut conflict in detect_spec_conflicts(&pair) {
                    conflict.summary = format!(
                        "Different declared values for {} in {} and {}",
                        k.trim_start_matches('|'),
                        a.path,
                        b.path
                    );
                    result.push(conflict);
                }
            }
        }
    }
    result
}
#[test]
fn scoped_claims() {
    assert_eq!(
        claims("Scope: web\nLimit shall be 01."),
        claims("scope: WEB\nlimit = 1")
    );
    assert_ne!(claims("scope: db\nlimit=1"), claims("scope: web\nlimit=1"));
}
