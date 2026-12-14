use ontogen_core::review::{inspect, probe};
use std::fs;

#[test]
fn evidence_distinguishes_execution_and_survival() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    fs::create_dir(w.join("tests")).unwrap();
    let src = "def delta(n):\n if n < 0:raise ValueError\n return n + 1\n";
    fs::write(w.join("delta.py"), src).unwrap();
    let test = w.join("tests/test_delta.py");
    let put = |body: &str| {
        fs::write(&test,format!("import unittest\nfrom delta import delta\nclass T(unittest.TestCase):\n def test_value(self):\n  {body}\n")).unwrap()
    };
    put("if False:assert delta(0)\n  self.assertEqual(delta(0),delta(0))");
    let evidence = inspect(w);
    assert_eq!(evidence["eligible_assertions"], 0);
    let weak = probe(w);
    assert_eq!(weak["baseline"]["run"], 1);
    assert_eq!(weak["verification_confidence"], "insufficient_evidence");
    put("self.assertEqual(delta(0),1)\n  with self.assertRaises(ValueError):delta(-1)");
    let strong = probe(w);
    assert_eq!(strong["verification_confidence"], "verified", "{strong}");
    assert_eq!(strong["mutations"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(w.join("delta.py")).unwrap(), src);
    put("self.fail()");
    assert_eq!(probe(w)["decision"], "failed");
}

#[test]
fn tracks_import_chains_and_literal_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    fs::write(
        w.join("SPEC.md"),
        "Constant RETRIES = 2\nOnly the data layer may import sqlite3.",
    )
    .unwrap();
    fs::write(w.join("view.py"), "import relay\nRETRIES: int = 3").unwrap();
    fs::write(w.join("relay.py"), "import sqlite3").unwrap();
    let result = inspect(w);
    assert_eq!(result["implementation"][0][1], 2);
    assert_eq!(result["layer"][1][0], "view.py");
    assert_eq!(result["layer"][1][4][1], "relay");
}
