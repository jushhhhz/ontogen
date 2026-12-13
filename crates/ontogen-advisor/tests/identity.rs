use ontogen_advisor::{AssessOptions, assess_workspace, specs::SpecAuthority};
#[test]
fn same_length_change_and_unsigned_spec() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("PRD.md");
    std::fs::write(&p, "blue").unwrap();
    let assess = || assess_workspace(d.path(), &AssessOptions::default()).unwrap();
    let a = assess();
    assert_eq!(a.checkpoint.revision, assess().checkpoint.revision);
    std::fs::write(&p, "pink").unwrap();
    assert_ne!(a.checkpoint.revision, assess().checkpoint.revision);
    assert_ne!(a.spec_index.entries[0].authority, SpecAuthority::Approved);
}
