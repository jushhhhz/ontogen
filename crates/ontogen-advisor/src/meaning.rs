use crate::governance::SpecConflict;
use crate::specs::{SpecAuthority, SpecificationIndex};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, PartialEq)]
enum Value {
    Number(f64, &'static str),
    Text(String),
}
fn value(s: &str) -> Value {
    let s = s.trim();
    let split = s.find(|c: char| c.is_alphabetic()).unwrap_or(s.len());
    let Ok(n) = s[..split].trim().parse::<f64>() else {
        return Value::Text(s.into());
    };
    let (scale, dim) = match s[split..].trim() {
        "" => (1., "scalar"),
        "ms" => (1., "time"),
        "s" => (1000., "time"),
        "min" => (60000., "time"),
        "h" => (3600000., "time"),
        "b" => (1., "bytes"),
        "kb" => (1000., "bytes"),
        "mb" => (1000000., "bytes"),
        "gb" => (1000000000., "bytes"),
        "kib" => (1024., "bytes"),
        "mib" => (1048576., "bytes"),
        "gib" => (1073741824., "bytes"),
        _ => return Value::Text(s.into()),
    };
    Value::Number(n * scale, dim)
}
#[derive(Debug)]
struct Rule {
    op: String,
    v: Value,
    line: usize,
    path: String,
}
fn incompatible(a: &Rule, b: &Rule) -> bool {
    let cmp = match (&a.v, &b.v) {
        (Value::Number(x, d), Value::Number(y, e)) if d == e => x.partial_cmp(y),
        (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
        _ => None,
    };
    let Some(ord) = cmp else { return false };
    let (x, y) = (a.op.as_str(), b.op.as_str());
    if x == "=" {
        return match y {
            "=" => !ord.is_eq(),
            "!=" => ord.is_eq(),
            "<" => !ord.is_lt(),
            "<=" => ord.is_gt(),
            ">" => !ord.is_gt(),
            ">=" => ord.is_lt(),
            _ => false,
        };
    }
    if y == "=" {
        return incompatible(b, a);
    }
    if x.starts_with('<') && y.starts_with('>') {
        return incompatible(b, a);
    }
    x.starts_with('>')
        && y.starts_with('<')
        && (ord.is_gt() || ord.is_eq() && (x == ">" || y == "<"))
}
pub fn conflicts(root: &Path, index: &SpecificationIndex) -> Vec<SpecConflict> {
    let mut groups: BTreeMap<_, Vec<Rule>> = BTreeMap::new();
    let mut out = vec![];
    for doc in &index.entries {
        if doc.authority != SpecAuthority::Approved
            || !matches!(doc.kind.as_str(), "prd" | "trd" | "sdd" | "roadmap")
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&doc.path)) else {
            continue;
        };
        let mut scope = String::new();
        for (i, line) in text.lines().enumerate() {
            let mut s = line
                .trim()
                .trim_end_matches('.')
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(v) = s.strip_prefix("scope:") {
                scope = v.trim().to_string();
                continue;
            }
            s = s.replace("shall ", "must ");
            for (phrase, op) in [
                ("must not equal", "!="),
                ("must not be", "!="),
                ("must be at least", ">="),
                ("must be at most", "<="),
                ("must equal", "="),
                ("must be", "="),
                (" is not ", "!="),
                (" is ", "="),
                ("==", "="),
            ] {
                s = s.replace(phrase, op)
            }
            let Some((key, op, val)) = ["!=", "<=", ">=", "=", "<", ">"]
                .into_iter()
                .find_map(|op| s.split_once(op).map(|(k, v)| (k.trim(), op, v.trim())))
            else {
                continue;
            };
            if key.is_empty() || val.is_empty() {
                continue;
            }
            let rule = Rule {
                op: op.into(),
                v: value(val),
                line: i + 1,
                path: doc.path.clone(),
            };
            if matches!(rule.v, Value::Text(_)) && !matches!(op, "=" | "!=") {
                continue;
            }
            let prior = groups
                .entry((doc.kind.clone(), scope.clone(), key.to_string()))
                .or_default();
            if let Some(prev) = prior.iter().find(|p| incompatible(p, &rule)) {
                let hash = Sha256::digest(format!(
                    "{}:{}:{}:{}:{}:{}",
                    prev.path, prev.line, doc.path, rule.line, scope, key
                ));
                out.push(SpecConflict {
                    conflict_id: format!("conf-{}", &format!("{hash:x}")[..12]),
                    kind: doc.kind.clone(),
                    doc_a: prev.path.clone(),
                    doc_b: doc.path.clone(),
                    summary: format!(
                        "Incompatible {key} constraints in {} line {} and {} line {}",
                        prev.path, prev.line, doc.path, rule.line
                    ),
                });
            }
            prior.push(rule);
        }
    }
    out
}
#[test]
fn comparisons() {
    let r = |op: &str, v: &str| Rule {
        op: op.into(),
        v: value(v),
        line: 1,
        path: String::new(),
    };
    assert!(incompatible(&r(">", "1 s"), &r("<=", "1000 ms")));
    assert!(!incompatible(&r(">=", "1 s"), &r("<=", "1000 ms")));
    assert!(incompatible(&r("!=", "enabled"), &r("=", "enabled")));
    assert!(!incompatible(&r("=", "1 s"), &r("=", "1 mb")));
}
