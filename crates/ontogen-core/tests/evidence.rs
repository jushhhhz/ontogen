use ontogen_core::review::guidance;
use rusqlite::Connection;
use std::fs;
#[test]
fn feedback_is_contextual_and_never_injected() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("service.py"),
        "import json\ndef parse(x): return json.loads(x)",
    )
    .unwrap();
    let test = d.path().join("test_service.py");
    fs::write(&test, "def test_smoke(): assert callable(parse)").unwrap();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        r#"CREATE TABLE events(sequence INTEGER,kind TEXT,data TEXT);
 INSERT INTO events VALUES(1,'feedback','{"workflow":"wf","summary":"invalid json PRIVATE"}'),
 (2,'feedback','{"workflow":"other","summary":"json"}'),
 (3,'feedback','{"workflow":"wf","summary":"rollback"}');"#,
    )
    .unwrap();
    let first = guidance(d.path(), &db, "wf");
    assert_eq!(first["status"], "smoke_only");
    assert_eq!(first["matched_feedback"][0]["count"], 1);
    assert!(!first.to_string().contains("PRIVATE"));
    fs::write(test, "def test_parse(): assert parse('1')==1").unwrap();
    assert_eq!(
        guidance(d.path(), &db, "wf")["status"],
        "assertions_observed"
    );
}
