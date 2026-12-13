use ontogen_inference::slicer::*;
#[test]
fn ranges_must_be_visible() {
    let s = build_line_tagged_context(
        &[ArtifactInput {
            label: "demo".into(),
            path: None,
            content: "sample line\n".repeat(1000),
        }],
        128,
    );
    assert!(s.context_overflow);
    for (span, expected) in [
        ("[F1:L0001-L0002]", true),
        ("[F1:L0999]", false),
        ("[F1:L0999-L1000]", false),
        ("[F1:L0001-L1000]", false),
    ] {
        let raw = serde_json::json!({"verdict":"supported","evidence_refs":[span],"explanation":"test","next_check":"test"});
        assert_eq!(
            validate_verify_response(&raw.to_string(), &s.valid_spans, &s.file_line_counts).is_ok(),
            expected,
            "{span}"
        );
    }
}
