---
status: approved
---

# Canonical SQLite Schema v2 Contract (`ADR-002`, `ADR-004`, `ADR-010`, `C-01`)

## 1. Registry Table (`registry.sqlite3`)
```sql
CREATE TABLE IF NOT EXISTS events (
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    data TEXT NOT NULL,
    operation_id TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_events_operation_id
    ON events(operation_id) WHERE operation_id IS NOT NULL;
PRAGMA user_version = 2;
```

## 2. Transaction & Access Rules
- **Writes:** `BEGIN IMMEDIATE ... COMMIT` with `busy_timeout(10s)`.
- **Reads:** `?mode=ro` (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`).
- **Unsupported Future Schemas:** Any database with `PRAGMA user_version > 2` is rejected on both RO and RW paths.
- **Idempotency:** Reusing an `operation_id` with the same `kind` returns the original event with `"idempotent_replay": true`. Reusing an `operation_id` with a different `kind` is rejected.

## 3. Transactional Legacy Migration (`user_version < 2` -> `2`)
1. Inspect existing `PRAGMA user_version`.
2. If `user_version < 2` on an existing on-disk database, create a verified SQLite backup (`<db>.pre-v2.bak`) with SHA-256 verification before mutating.
3. Inside `BEGIN IMMEDIATE`, add `operation_id TEXT` if missing, create `idx_events_operation_id`, and set `PRAGMA user_version = 2`.
4. Commit, then run `PRAGMA integrity_check` (`ok`). Roll back on any pre-commit failure.
