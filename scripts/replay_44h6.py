"""Render reviewed 44H.6 dispositions only when all cited tests passed."""
import hashlib
import json
import re
import sys
from collections import Counter
from pathlib import Path

# Columns: CLI, fixture, interpretation. A dash means no direct evidence.
ROWS = """PASS rejection_never_initializes_or_upgrades wrong_kind_and_stray_journal_cannot_create_store acceptance_origin_and_feedback|-|Missing, wrong kind, foreign ID and wrong workflow rejected without writes.
-|PARTIAL origin_change_and_cyclic_predecessor_replay|Rehashed origin diverged and self-cycle invalidated the journal. No live origin verification.
PARTIAL acceptance_origin_and_feedback|PARTIAL operation_and_grant_boundaries|Feedback alone created no standalone store. No proposal approval path exercised.
-|PARTIAL operation_and_grant_boundaries rejected_writes_and_history_edits_leave_ledger_intact|Invalid grant strings and changed terms only. No timed expiry or cancellation state machine.
PARTIAL shadow_compares_conflicts_per_target_and_blocks_invalid_overrides|PARTIAL restored_conflict_is_local_and_choice_expires|Local choice and next task covered. Cancellation and abandonment untested.
PASS compare_full_request_and_preserve_retirement|PASS three_lineages_replay_old_snapshot_and_new_retraction|Historical receipt survived retirement or later changes without a second effect.
PARTIAL compare_full_request_and_preserve_retirement|PARTIAL operation_and_grant_boundaries|Changed source, instruction, family, scope and decision rejected. Expected revision tested separately. Workflow retry gap.
PASS compare_full_request_and_preserve_retirement|-|Reordering, duplicates and separator changes preserved identity and bytes.
PARTIAL simultaneous_first_writers_share_one_effect|PASS competing_replacements_have_one_winner|CLI checks duplicate identity only. Ledger races different changes at one revision.
PARTIAL rejection_never_initializes_or_upgrades compare_full_request_and_preserve_retirement|PARTIAL interrupt_and_retry|Unverifiable identity rejected. Switch interruption differs from a lost memory-write acknowledgment.
-|PASS replacement_survives_restart|Restart preserved replacement and independent scope.
-|PASS immediate_identity_survives_restart_and_can_be_replaced_again three_lineages_replay_old_snapshot_and_new_retraction|Exact retraction restored CSV once on a fresh target.
-|PASS only_immediate_predecessor_and_never_automatic_retirement_fallback retired_predecessors_cannot_be_skipped_or_reactivated|Retirement cannot implicitly restore or skip a version.
PARTIAL shadow_compares_conflicts_per_target_and_blocks_invalid_overrides|PASS exclusions_stop_reactivation_and_orphan_override rejected_decisions_and_interrupted_events_have_no_effect|Shadow invalid override only. Ledger refuses excluded targets and stale changes.
PARTIAL shadow_compares_conflicts_per_target_and_blocks_invalid_overrides|PASS restored_conflict_is_local_and_choice_expires independent_overlapping_lineages_keep_conflicts_visible|Conflict isolation demonstrated in selection and fixture tasks.
FAIL restored_registry_leaves_orphan_observable_without_repair acceptance_restore_surfaces|PASS historical_package_preserves_later_retirement_and_correction|CLI accepted incompatible rollback. Package review refused partial restore into populated destination.
FAIL* acceptance_restore_surfaces restored_registry_leaves_orphan_observable_without_repair|PARTIAL exclusions_stop_reactivation_and_orphan_override|Read preserved bytes and reported orphan. Current simulation selected it. Strict simulation withheld it. Fixture exclusion is explicit.
FAIL* shadow_missing_metadata_is_not_proof_of_authorization|PARTIAL historical_package_preserves_later_retirement_and_correction|Legacy review still selectable in current simulation. Package review exposes inspection state.
-|PARTIAL changed_artifact_and_missing_feedback_refuse_capture partial_foreign_damaged_and_divergent_inputs|Missing evidence rejected. Successful reviewed orphan recovery remains unproved.
FAIL acceptance_restore_surfaces|PARTIAL historical_package_preserves_later_retirement_and_correction|Empty restore omitted registry_only. Fixture classifies product without proving CLI exclusions.
-|PARTIAL committed_wal_only_changes_survive_checkpoint_attempt both_writers_and_competing_capture_are_excluded_until_seal changed_artifact_and_missing_feedback_refuse_capture|WAL and competing writers tested with bounded artifact changes.
-|PASS reopen_in_child scoped_conflict_does_not_inherit_task_override|Clean isolated reopen verified fixture contents and scoped behavior.
-|PASS package_rejects_changed_manifest_missing_blob_and_mixed_stores trusted_digest_does_not_permit_wrong_inventory_or_changed_instruction|Manifest, missing blob, mixed stores and unsupported schema refused.
-|PASS trusted_digest_does_not_permit_wrong_inventory_or_changed_instruction historical_package_preserves_later_retirement_and_correction|Duplicate and escaping paths and wrong workspace rejected.
-|PARTIAL pinned_readers_and_unsafe_control_straddle_commit interrupt_and_retry|Pinned readers and process termination tested separately. No combined history and eligibility publication barrier.
-|PARTIAL identical_guidance_distinguishes_retraction_from_rollback missing_foreign_and_inconsistent_reference three_lineages_replay_old_snapshot_and_new_retraction unchanged_history_cannot_certify_eligibility historical_package_preserves_later_retirement_and_correction|Stale lineage withheld. Matching history alone cannot certify current eligibility or detect total reference rollback.
-|PARTIAL interrupt_and_retry reset_pointer_and_lost_receipt_cannot_repeat_a_recorded_switch|Repeat effect blocked in fixture. Shared report omits payloads. No general receipt privacy proof."""


# Keep the historical failure mapping for pre-containment runs. Never mix eras.
CONTAINMENT = {
    "MEM-016": ("PASS mem016_preserves_feedback_memory_and_selection mem016_refuses_before_workspace_resolution",
                "Refusal preserved T1. All registry restoration is disabled."),
    "MEM-017": ("FAIL* legacy_orphan_remains_observable_without_repair",
                "Existing orphan remains selectable in current simulation. Strict mode withheld it."),
    "MEM-020": ("BLOCKED mem016_refuses_empty_unknown_and_standalone_destinations",
                "Even fresh recovery is disabled. Refusal lists exclusions."),
}


def render(log):
    spec = (Path(__file__).resolve().parents[1] / "specs/memory-integrity.json").read_bytes()
    digest = hashlib.sha256(spec.replace(b"\r\n", b"\n")).hexdigest()
    if digest != "485dc85da80b37c3abc0f36ec6126c5dfb0bf1fa0e91adb6b5cb0c5cc80ec492":
        raise ValueError("Re-review changed requirements")
    cases = json.loads(spec)["cases"]
    rows = ROWS.splitlines()
    if len(rows) != 27 or [c["id"] for c in cases] != [f"MEM-{i:03}" for i in range(1, 28)]:
        raise ValueError("Incomplete matrix")
    raw = Path(log).read_bytes()
    data = raw.decode("utf-16" if raw.startswith(b"\xff\xfe") else "utf-8-sig")
    if "FAILED" in data or "test result: ok." not in data:
        raise ValueError("Require successful workspace replay")
    passed = Counter(t.split("::")[-1] for t in re.findall(r"^test (\S+) \.\.\. ok\s*$", data, re.M))
    output = ["| Requirement | CLI | Fixture | Finding |", "|---|---|---|---|"]
    current = any(t.startswith("mem016_") or t == "legacy_orphan_remains_observable_without_repair" for t in passed)
    if current and {"acceptance_restore_surfaces", "restored_registry_leaves_orphan_observable_without_repair"} & passed.keys():
        raise ValueError("Mixed restore evidence")
    counts = [Counter(), Counter()]
    for case, row in zip(cases, rows):
        cli, fixture, note = row.split("|")
        if current and case["id"] in CONTAINMENT:
            cli, note = CONTAINMENT[case["id"]]
        columns = []
        for count, cell in zip(counts, [cli, fixture]):
            status, *tests = cell.split()
            if (status == "-") != (not tests) or any(passed[t] != 1 for t in tests):
                raise ValueError((case["id"], cell))
            count[status] += 1
            columns.append(status.replace("*", r"\*") + "".join(f"<br><code>{t}</code>" for t in tests))
        title = case["id"] + " " + case["scenario"]
        output.append("| " + " | ".join([title, *columns, note]) + " |")
    for label, count in zip(["CLI", "Fixture"], counts):
        output.append("\n" + label + " counts " + ", ".join(f"{k} {v}" for k, v in count.items()))
    return "\n".join(output)


if __name__ == "__main__":
    print(render(sys.argv[1]))
