//! Read-only simulations. No policy here authorizes or changes live retrieval.
use crate::standalone_db::{SelectedMemory, select_snapshot};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

use crate::standalone_db::CONTEXT_BUDGET_BYTES as BUDGET;
pub struct Context<'a> {
    pub workflow: &'a str,
    pub changed: &'a [String],
    pub outputs: &'a [String],
    pub choice: Option<&'a str>,
    pub choice_path: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Eligibility {
    Retired,
    Invalid,
    Indeterminate,
    Orphan,
    Mismatch,
    Legacy,
}
impl Eligibility {
    pub(super) fn classify(status: &str, origin: &str, issues: &[&str]) -> Self {
        match (status, origin) {
            ("retired", _) => Self::Retired,
            ("active", "registry_missing") => Self::Indeterminate,
            ("active", "orphan_origin") => Self::Orphan,
            ("active", "workflow_mismatch") => Self::Mismatch,
            ("active", "matching_legacy_origin") if issues.is_empty() => Self::Legacy,
            _ => Self::Invalid,
        }
    }
    pub(super) fn assessment(self) -> &'static str {
        match self {
            Self::Retired => "retired",
            Self::Legacy => "provenance_unverified",
            _ => "would_withhold",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Retired => "retired",
            Self::Legacy => "legacy_review",
            Self::Invalid => "invalid_metadata",
            Self::Indeterminate => "indeterminate",
            Self::Orphan => "orphan_origin",
            Self::Mismatch => "workflow_mismatch",
        }
    }
}

type Inventory = BTreeMap<String, Eligibility>;
type Delivery = (String, Option<usize>);
type Groups = BTreeMap<(Option<usize>, String), usize>;
struct Simulation {
    order: Vec<Delivery>,
    delivered: BTreeSet<Delivery>,
    conflicts: BTreeMap<usize, Value>,
    skipped: BTreeSet<Delivery>,
    used: usize,
}
fn entries(items: impl IntoIterator<Item = Delivery>) -> Vec<Value> {
    items
        .into_iter()
        .map(|(id, target)| json!({"memory_id":id,"target":target}))
        .collect()
}

fn simulate(
    db: Option<&Connection>,
    ctx: &Context,
    paths: &[String],
    groups: &mut Groups,
    include: impl Fn(&str) -> bool,
) -> Result<Simulation, &'static str> {
    let run = |budget| {
        select_snapshot(
            db,
            ctx.workflow,
            ctx.changed,
            paths,
            budget,
            ctx.choice,
            ctx.choice_path,
            &include,
        )
    };
    let (selected, conflicts) = run(BUDGET).map_err(|e| {
        if e.0.contains("exceeds the context budget") {
            "override_over_budget"
        } else if e.0.contains("override") {
            "invalid_override"
        } else {
            "selection_unavailable"
        }
    })?;
    let (unbounded, _) = run(usize::MAX).map_err(|_| "selection_unavailable")?;
    let index = |path: &str| paths.iter().position(|s| s == path).map(|n| n + 1);
    let binding = |m: &SelectedMemory| (m.id.clone(), m.target_path.as_deref().and_then(index));
    let order: Vec<_> = selected.iter().map(binding).collect();
    let delivered: BTreeSet<_> = order.iter().cloned().collect();
    let used = selected.iter().map(|m| m.context_line().len() + 1).sum();
    let skipped = unbounded
        .iter()
        .map(binding)
        .filter(|k| !delivered.contains(k))
        .collect();
    let mut sanitized = BTreeMap::new();
    for c in conflicts {
        let target = c["target_path"].as_str().and_then(index);
        let key = c["decision_key"].as_str();
        let family = key
            .or_else(|| c["incident_family_id"].as_str())
            .unwrap_or_default();
        let next = groups.len() + 1;
        let group = *groups.entry((target, family.to_string())).or_insert(next);
        sanitized.insert(
            group,
            json!({"group":group,"target":target,"keyed":key.is_some(),
            "members":c["memory_ids"],"selected":c["selected_for_task"]}),
        );
    }
    Ok(Simulation {
        order,
        delivered,
        conflicts: sanitized,
        skipped,
        used,
    })
}

fn view(
    run: &Result<Simulation, &str>,
    reference: &Result<Simulation, &str>,
    override_requested: bool,
) -> Value {
    let state = match run {
        Ok(s) => s,
        Err(reason) => return json!({"status":reason,"impact":null}),
    };
    let impact=reference.as_ref().ok().map(|base|{
        let before=&base.conflicts;
        let after=&state.conflicts;
        json!({
            "newly_delivered":entries(state.delivered.difference(&base.delivered).cloned()),
            "no_longer_delivered":entries(base.delivered.difference(&state.delivered).cloned()),
            "conflicts_removed":before.keys().filter(|k|!after.contains_key(k)).collect::<Vec<_>>(),
            "conflicts_added":after.keys().filter(|k|!before.contains_key(k)).collect::<Vec<_>>(),
            "conflicts_changed":before.keys().filter(|k|after.contains_key(k) && before[k]!=after[k]).collect::<Vec<_>>(),
            "budget_delta":state.used as i64-base.used as i64,
        })
    });
    json!({"status":"ok","override":if override_requested {"applicable"}else{"none"},
        "delivered":entries(state.order.iter().cloned()),"budget_used":state.used,
        "budget_skipped":entries(state.skipped.iter().cloned()),
        "conflicts":state.conflicts.values().collect::<Vec<_>>(),"impact":impact})
}

mod gate;

pub(super) fn compare(db: Option<&Connection>, inventory: &Inventory, ctx: &Context) -> Value {
    let mut groups = Groups::new();
    let mut seen = BTreeSet::new();
    let targets = if ctx.outputs.is_empty() {
        ctx.changed
    } else {
        ctx.outputs
    };
    let paths: Vec<_> = targets
        .iter()
        .map(|s| s.replace('\\', "/"))
        .filter(|s| seen.insert(s.clone()))
        .collect();
    let current = simulate(db, ctx, &paths, &mut groups, |_| true);
    let compatibility = simulate(db, ctx, &paths, &mut groups, |id| {
        inventory.get(id) == Some(&Eligibility::Legacy)
    });
    // Neither v1 nor v2 stores evidence sufficient for strict eligibility.
    let strict = simulate(db, ctx, &paths, &mut groups, |_| false);
    let requested = ctx.choice.is_some();
    let classes: BTreeMap<_, _> = inventory.iter().map(|(k, v)| (k, v.label())).collect();
    json!({"gate":gate::assess(inventory,&current,&compatibility,&strict),"enforced":false,"inventory":{"class_by_id":classes,
        "compatibility_count":inventory.values().filter(|v|**v==Eligibility::Legacy).count(),
        "strict_count":0,"strict_reason":"no_verified_authorization_in_schema"},
        "target_source":if ctx.outputs.is_empty(){"changed"}else{"output-target"},
        "target_count":paths.len(),"budget_bytes":BUDGET,
        "current":view(&current,&current,requested),
        "compatibility":view(&compatibility,&current,requested),
        "strict":view(&strict,&current,requested)})
}
