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
    condition: Option<String>,
    except: Option<String>,
    fallback: bool,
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
// Explicit guards denote mutually exclusive modes within a scope.
// A default applies only where no more specific requirement governs the key.
fn overlap(a: &Rule, b: &Rule) -> bool {
    if a.fallback != b.fallback {
        return false;
    }
    match (&a.condition, &b.condition) {
        (Some(x), Some(y)) => x == y,
        (Some(x), None) => b.except.as_ref() != Some(x),
        (None, Some(y)) => a.except.as_ref() != Some(y),
        _ => true,
    }
}

// The only pairwise-compatible empty intersection for real-valued bounds
// and point exclusions has a closed singleton with its sole value excluded.
fn excluded_point<'a>(prior: &'a [Rule], rule: &Rule) -> Option<(&'a Rule, &'a Rule)> {
    if !matches!(rule.v, Value::Number(..)) || !matches!(rule.op.as_str(), ">=" | "<=" | "!=") {
        return None;
    }
    let mut related = prior.iter().filter(|p| {
        p.v == rule.v
            && overlap(p, rule)
            && p.op != rule.op
            && matches!(p.op.as_str(), ">=" | "<=" | "!=")
    });
    while let Some(a) = related.next() {
        if let Some(b) = related.clone().find(|b| b.op != a.op && overlap(a, b)) {
            return Some((a, b));
        }
    }
    None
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
            let fallback = s.starts_with("default: ");
            if fallback {
                s = s[9..].to_owned();
            }
            let condition = if let Some(rest) = s.strip_prefix("if ") {
                let Some((guard, body)) = rest.split_once(',') else {
                    continue;
                };
                let mode = guard.trim().to_owned();
                s = body.trim().to_owned();
                Some(mode)
            } else {
                None
            };
            let except = if let Some((body, exception)) = s.split_once(" except ") {
                if condition.is_some() {
                    continue;
                }
                let value = exception.trim().to_owned();
                s = body.trim().to_owned();
                Some(value)
            } else {
                None
            };
            if s.contains(" unless ") || s.contains(" if ") {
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
                condition,
                except,
                fallback,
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
            let conflict = prior
                .iter()
                .find(|p| overlap(p, &rule) && incompatible(p, &rule))
                .map(|a| (a, None))
                .or_else(|| excluded_point(prior, &rule).map(|(a, b)| (a, Some(b))));
            if let Some((prev, third)) = conflict {
                let detail = third
                    .map(|r| format!(" and {} line {}", r.path, r.line))
                    .unwrap_or_default();
                let hash = Sha256::digest(format!(
                    "{}:{}:{}:{}:{}:{}{detail}",
                    prev.path, prev.line, doc.path, rule.line, scope, key
                ));
                out.push(SpecConflict {
                    conflict_id: format!("conf-{}", &format!("{hash:x}")[..12]),
                    kind: doc.kind.clone(),
                    doc_a: prev.path.clone(),
                    doc_b: doc.path.clone(),
                    summary: format!(
                        "Incompatible {key} constraints in {} line {} and {} line {}{detail}",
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
        condition: None,
        except: None,
        fallback: false,
        op: op.into(),
        v: value(v),
        line: 1,
        path: String::new(),
    };
    assert!(excluded_point(&[r(">=", "1 s"), r("!=", "1000 ms")], &r("<=", "1 s")).is_some());
    let mut fallback = r("=", "1");
    fallback.fallback = true;
    assert!(!overlap(&fallback, &r("=", "2")));
    assert!(incompatible(&r(">", "1 s"), &r("<=", "1000 ms")));
    assert!(!incompatible(&r(">=", "1 s"), &r("<=", "1000 ms")));
    assert!(incompatible(&r("!=", "enabled"), &r("=", "enabled")));
    assert!(!incompatible(&r("=", "1 s"), &r("=", "1 mb")));
}
