1. Read every line of F2 (log) and check test names and pass/fail status (ok vs FAILED).
2. If F2 contains FAILED or assertion failed, set verdict to "contradicted".
3. If F2 contains a passing test (... ok) whose name matches the changed feature in F1 (diff) and 0 failed, set verdict to "supported".
4. If F2 has no FAILED tests and only runs unrelated or primary-only tests that do not cover the changed feature in F1, set verdict to "insufficient_evidence".
5. Cite both the relevant diff line [F1:L####] and log line [F2:L####] in evidence_refs.