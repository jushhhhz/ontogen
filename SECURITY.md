# Security Policy

## Security Boundaries
Ontogen is designed around local-first execution and explicit human control:
- **Human-only approval & rollback (`ADR-003`):** `approve` and `rollback` are never exposed as agent-callable MCP tools.
- **Read-only inspection (`ADR-002`):** Inference and diagnostic reads use `?mode=ro` SQLite connections.
- **Verified command references:** Portable recipes exported to `.ontogen/active.json` use `command_ref` SHA-256 verification.

## Reporting a Vulnerability
Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via GitHub Security Advisories (or contact the repository maintainer directly) with:
1. A description of the vulnerability and affected crate or distribution.
2. Steps to reproduce or a minimal proof of concept.
3. Any suggested mitigation.
