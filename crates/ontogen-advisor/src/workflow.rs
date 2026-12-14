//! Bounded, read-only suggestions built from the same scan as the assessment.
use super::findings::{Finding, Priority};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) fn plan(findings: &[Finding], evidence: &Value) -> Value {
    let mut seen = BTreeSet::new();
    let mut actions = Vec::new();
    let mut remaining = 800usize;
    let mut add = |text: &str, source: Value| {
        // Never turn free-form specification or feedback text into instructions.
        if text.is_empty() || source.is_null() || !seen.insert(text.to_lowercase()) {
            return;
        }
        let action = json!({"check":text,"source":source});
        let cost = action.to_string().chars().count() + 1;
        if actions.len() < 4 && cost <= remaining {
            actions.push(action);
            remaining -= cost;
        }
    };
    let complete = evidence["partial"] == false;
    let mut ranked: Vec<_> = findings
        .iter()
        .filter(|f| f.category != "testing")
        .collect();
    ranked.sort_by_key(|f| match f.priority {
        Priority::P0 => 0,
        Priority::P1 => 1,
        Priority::P2 => 2,
        _ => 3,
    });
    for f in ranked {
        let text = match f.category.as_str() {
            "specifications" if f.finding_id.starts_with("conf-") => {
                "Resolve conflicting constraints at the cited lines before editing."
            }
            "implementation" => "Check the declared constant against the source assignment.",
            "layer" | "cycle" => "Verify the dependency direction along the reported import chain.",
            _ => continue,
        };
        add(text, json!({"finding":f.finding_id}));
    }
    for tip in evidence["suggested_checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|_| complete)
        .filter_map(Value::as_str)
    {
        add(tip, evidence["check_sources"][tip].clone());
    }
    // Preserve a testing warning in findings, without injecting the same generic
    // reminder into every project-specific action list.
    json!({"actions":actions,"scan_partial":!complete,"coverage":"structural_only",
        "testing_gap":findings.iter().any(|f| f.category == "testing")})
}

#[test]
fn limit_and_deduplicate() {
    let e = json!({"partial":false,"suggested_checks":["x","x","y","a","b","c","missing"],
        "check_sources":{"x":["a",1],"y":["b",2],"a":["c",3],"b":["d",4],"c":["e",5]}});
    let p = plan(&[], &e);
    assert_eq!(p["actions"].as_array().unwrap().len(), 4);
    assert_eq!(p["actions"][1]["check"], "y");
    assert!(plan(&[], &json!({}))["scan_partial"].as_bool().unwrap());
    let long = "z".repeat(820);
    let huge = json!({"suggested_checks":["x"],"check_sources":{"x":[long,1]}});
    assert_eq!(plan(&[], &huge)["actions"], json!([]));
}

#[test]
fn incomplete_scans_withhold_topic_hints() {
    let e = json!({"partial":true,"suggested_checks":["x"],"check_sources":{"x":["a",1]}});
    assert_eq!(plan(&[], &e)["actions"], json!([]));
}
