//! A task-level diagnostic over the same snapshots used for the impact report.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    Pass,
    Review,
    Blocked,
    Fail,
}
impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Review => "REVIEW_REQUIRED",
            Self::Blocked => "BLOCKED",
            Self::Fail => "FAIL",
        }
    }
}
type Run = Result<Simulation, &'static str>;

fn policy(inventory: &Inventory, current: &Run, candidate: &Run, strict: bool) -> (Verdict, Value) {
    use Verdict::*;
    let mut verdict = Pass;
    let mut reasons = BTreeSet::new();
    let mut flag = |severity, code| {
        verdict = verdict.max(severity);
        reasons.insert(code);
    };
    if inventory.values().any(|v| *v == Eligibility::Indeterminate) {
        flag(Blocked, "indeterminate_origin");
    }
    for (proposed, run) in [(false, current), (true, candidate)] {
        let state = match run {
            Err(reason) => {
                flag(Blocked, *reason);
                continue;
            }
            Ok(state) => state,
        };
        if state.used > BUDGET
            || state.order.len() != state.delivered.len()
            || state.order.iter().cloned().collect::<BTreeSet<_>>() != state.delivered
            || !state.skipped.is_disjoint(&state.delivered)
        {
            flag(Fail, "inconsistent_selection");
        }
        for (id, _) in state.delivered.union(&state.skipped) {
            match inventory.get(id) {
                None => flag(Blocked, "missing_inventory"),
                Some(Eligibility::Retired) => flag(Fail, "retired_selected"),
                Some(class) if proposed && (strict || *class != Eligibility::Legacy) => {
                    flag(Fail, "ineligible_candidate")
                }
                _ => {}
            }
        }
    }
    if let (Ok(a), Ok(b)) = (current, candidate) {
        if !b.delivered.is_subset(&a.delivered) {
            flag(Review, "newly_delivered");
        }
        if !a.delivered.is_subset(&b.delivered) {
            flag(Review, "no_longer_delivered");
            if a.delivered.len() == b.delivered.len() {
                flag(Review, "substitution");
            }
        }
        if a.delivered == b.delivered && a.order != b.order {
            flag(Review, "delivery_reordered");
        }
        if a.used != b.used {
            flag(Review, "budget_changed");
        }
        if a.skipped != b.skipped {
            flag(Review, "budget_skips_changed");
        }
        if !a.skipped.is_disjoint(&b.delivered) || !b.skipped.is_disjoint(&a.delivered) {
            flag(Review, "budget_displacement");
        }
        for (id, group) in &a.conflicts {
            match b.conflicts.get(id) {
                None => flag(Review, "conflicts_removed"),
                Some(other) if other != group => flag(Review, "conflicts_changed"),
                _ => {}
            }
        }
        if b.conflicts.keys().any(|k| !a.conflicts.contains_key(k)) {
            flag(Review, "conflicts_added");
        }
    }
    (verdict, json!({"status":verdict.label(),"reasons":reasons}))
}

pub(super) fn assess(
    inventory: &Inventory,
    current: &Run,
    compatibility: &Run,
    strict: &Run,
) -> Value {
    let (a, compat) = policy(inventory, current, compatibility, false);
    let (b, proof) = policy(inventory, current, strict, true);
    json!({"status":a.max(b).label(),"compatibility":compat,"strict":proof})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(ids: &[&str]) -> Run {
        let order: Vec<_> = ids.iter().map(|id| (id.to_string(), None)).collect();
        Ok(Simulation {
            delivered: order.iter().cloned().collect(),
            order,
            conflicts: BTreeMap::new(),
            skipped: BTreeSet::new(),
            used: ids.len(),
        })
    }
    #[test]
    fn incomplete_and_inconsistent_evidence_cannot_pass() {
        let a = run(&["a"]);
        assert_eq!(
            assess(&Inventory::new(), &a, &a, &run(&[]))["status"],
            "BLOCKED"
        );
        let inv = Inventory::from([("a".into(), Eligibility::Legacy)]);
        assert_eq!(assess(&inv, &a, &a, &a)["strict"]["status"], "FAIL");
        assert_eq!(
            assess(&inv, &a, &run(&["a", "a"]), &Err("invalid_override"))["status"],
            "FAIL"
        );
    }
    #[test]
    fn order_and_added_group_are_independent_changes() {
        let inv = Inventory::from([
            ("a".into(), Eligibility::Legacy),
            ("b".into(), Eligibility::Legacy),
        ]);
        let a = run(&["a", "b"]);
        let mut b = run(&["b", "a"]);
        b.as_mut().unwrap().conflicts.insert(1, json!({"group":1}));
        assert_eq!(
            policy(&inv, &a, &b, false).1["reasons"],
            json!(["conflicts_added", "delivery_reordered"])
        );
    }
}
