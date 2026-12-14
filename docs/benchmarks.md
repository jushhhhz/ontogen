# Benchmarks & Empirical Evidence

## Ontogen Plugin A/B Benchmarks (3 Blind Experiments)

| Experiment | Tasks | Control | Ontogen | Relative Gain | Escaped Defects |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **VaultFlow Durability** | `P1`–`P4` | `16/20` (`0/4` full) | `20/20` (`4/4` full) | **+25.0%** | `4 → 0` |
| **Bastion Security CWE** | `S1`–`S4` | `19/20` (`3/4` full) | `20/20` (`4/4` full) | **+5.3%** | `1 → 0` |
| **SyncQueue v0.4.0** | `Q1`–`Q3` | `12/12` (`3/3` full) | `12/12` (`3/3` full) | `0.0%` (`+18.8%` unit tests) | `0 → 0` |
| **Combined Total** | **11 tasks** | **`47/52` (`90.4%`)** | **`52/52` (`100%`)** | **+10.6%** | **`5 → 0`** |

## Methodological Caveats
- **Not 52 independent subjects:** The 52 checks span 11 paired tasks across 3 targeted experiments and should not be generalized to all software engineering tasks.
- **Plugin vs. Standalone claims are distinct:** Plugin A/B results measure Antigravity + Ontogen verification workflows. Standalone local-model procedural adaptation is governed separately by [ADR-011](./adrs.md) and [release-gates.yaml](../specs/release-gates.yaml) (`48` held-out + `30` retention cases, `b >= 6, c = 0`, McNemar `p < 0.05`, currently `deferred_pending_model_selection`).
