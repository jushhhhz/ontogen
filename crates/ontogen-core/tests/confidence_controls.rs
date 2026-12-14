use ontogen_core::review::{inspect, probe};
use std::fs;

#[test]
fn static_tips_require_code_evidence() {
    let w = tempfile::tempdir().unwrap();
    let file = w.path().join("service.py");
    fs::write(&file, "# sqlite3 path revision\nlabel = 'json casefold'\n").unwrap();
    let scan = inspect(w.path());
    assert_eq!(scan["partial"], false);
    assert_eq!(scan["suggested_checks"].as_array().unwrap().len(), 0);
    fs::write(file, "import sqlite3\n").unwrap();
    let scan = inspect(w.path());
    let tip = scan["suggested_checks"][0].as_str().unwrap();
    assert!(tip.contains("transaction"));
    assert_eq!(scan["check_sources"][tip][1], 1);
}

#[test]
fn opt_out_precedes_test_execution() {
    let w = tempfile::tempdir().unwrap();
    fs::create_dir(w.path().join(".ontogen")).unwrap();
    fs::write(w.path().join(".ontogen/no-probe"), "").unwrap();
    let result = probe(w.path());
    assert_eq!(result["reason"], "opted_out");
    assert_eq!(result["verification_confidence"], "inconclusive");
    assert!(result.get("baseline").is_none());
}
