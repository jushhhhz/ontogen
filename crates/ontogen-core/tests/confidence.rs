use ontogen_core::review::{confidence, inspect};
use serde_json::json;
#[test]
fn decision_precedence() {
    let cmd = json!({"id":"python-unittest","decision":"passed"});
    let run = &[cmd];
    let mut e = json!({"status":"assertions_observed","partial":false,"eligible_assertions":2,"negative_checks":1,"boundary_checks":1});
    assert_eq!(confidence("passed", &e, run), "insufficient_evidence");
    assert_eq!(confidence("failed", &e, run), "failed");
    assert_eq!(confidence("passed", &e, &[]), "inconclusive");
    e["negative_checks"] = json!(0);
    assert_eq!(confidence("passed", &e, run), "insufficient_evidence");
    e["partial"] = json!(true);
    assert_eq!(confidence("passed", &e, run), "inconclusive");
}
#[test]
fn distinguish_test_signals() {
    let d = tempfile::tempdir().unwrap();
    let tests = d.path().join("tests");
    std::fs::create_dir(&tests).unwrap();
    let file = tests.join("test_app.py");
    std::fs::write(&file,"class T(TestCase):\n def test_it(self):\n  assert True\n  self.assertEqual(1,1)\n  assert callable(run)").unwrap();
    assert_eq!(inspect(d.path())["trivial_assertions"], 3);
    std::fs::write(file,"class T(TestCase):\n def test_it(self):\n  self.assertEqual(run([]),0)\n  with self.assertRaises(ValueError): run(None)").unwrap();
    let e = inspect(d.path());
    assert_eq!(e["negative_checks"], 1);
    assert_eq!(e["eligible_assertions"], 2);
    assert_eq!(e["boundary_checks"], 2);
}
