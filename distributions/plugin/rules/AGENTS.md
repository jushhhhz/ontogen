# Ontogen Workspace Verification

When the target project or workspace contains `.ontogen/registry.sqlite3` or `.ontogen/active.json`, activate and follow the `ontogen-workflow` skill before concluding any code or configuration change:
1. Query `status` (passing `--changed <modified-paths>` when specific files were edited) to pin the active verification recipe ID and checklist.
2. Execute the applicable checklist checks within your authorized project tools and report the pinned Ontogen recipe ID with the verification results.

If `.ontogen/` is not present in the target project, do not initialize or run Ontogen unless the user explicitly asks to use Ontogen.
