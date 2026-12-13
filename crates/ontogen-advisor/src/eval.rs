use serde::{Deserialize, Serialize};

use crate::ADVISOR_SCHEMA_VERSION;
use crate::audit::{AuditDepth, AuditUrgencyFactors, AuditUrgencyWeights};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditArm {
    ArmAManualOnly,
    ArmBFixedInterval,
    ArmCAdaptive,
    ArmDAdaptiveWithRecipes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalCase {
    pub case_id: String,
    pub incident_family: String,
    pub description: String,
    pub factors: AuditUrgencyFactors,
    pub is_critical_deterministic: bool,
    pub is_milestone_or_release: bool,
    pub matches_approved_recipe: bool,
    pub expected_detection: bool,
    pub elapsed_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalDatasetManifest {
    pub dataset_version: String,
    pub freeze_state: String,
    pub isolated_from_ontogen_48_30: bool,
    pub seed: u64,
    pub cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmMetrics {
    pub arm: AuditArm,
    pub total_cases: usize,
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    pub precision: f64,
    pub recall: f64,
    pub critical_bypass_hits: usize,
    pub total_audits_dispatched: usize,
    #[serde(default)]
    pub unnecessary_dispatches: usize,
    pub coverage_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalReport {
    pub schema_version: String,
    pub dataset_version: String,
    pub isolated_from_ontogen_48_30: bool,
    pub arms: Vec<ArmMetrics>,
    pub note: String,
}

/// Synthetic ADV-6 fixture manifest strictly isolated from Ontogen's frozen 48 held-out and 30 retention cases.
pub fn default_adv6_fixture_manifest() -> EvalDatasetManifest {
    EvalDatasetManifest {
        dataset_version: "adv6-synth-v1.0".to_string(),
        freeze_state: "isolated_deterministic_baseline".to_string(),
        isolated_from_ontogen_48_30: true,
        seed: 20261214,
        cases: vec![
            EvalCase {
                case_id: "adv6-01".to_string(),
                incident_family: "benign-edit".to_string(),
                description: "Routine comment/formatting edit".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(5.0),
                    component_risk: Some(5.0),
                    project_drift: Some(0.0),
                    milestone_importance: Some(10.0),
                    elapsed_active_time: Some(5.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: false,
                elapsed_secs: 300,
            },
            EvalCase {
                case_id: "adv6-02".to_string(),
                incident_family: "secret-exposure".to_string(),
                description: "Exposed .env secret detected during rapid edit".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(10.0),
                    component_risk: Some(15.0),
                    project_drift: Some(0.0),
                    milestone_importance: Some(10.0),
                    elapsed_active_time: Some(5.0),
                },
                is_critical_deterministic: true,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: true,
                elapsed_secs: 600,
            },
            EvalCase {
                case_id: "adv6-03".to_string(),
                incident_family: "spec-conflict".to_string(),
                description: "Duplicate approved PRD without supersession".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(40.0),
                    component_risk: Some(50.0),
                    project_drift: Some(70.0),
                    milestone_importance: Some(60.0),
                    elapsed_active_time: Some(30.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: true,
                elapsed_secs: 1200,
            },
            EvalCase {
                case_id: "adv6-04".to_string(),
                incident_family: "milestone-claim".to_string(),
                description: "Milestone completion claimed without verification receipt".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(30.0),
                    component_risk: Some(40.0),
                    project_drift: Some(50.0),
                    milestone_importance: Some(90.0),
                    elapsed_active_time: Some(20.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: true,
                matches_approved_recipe: false,
                expected_detection: true,
                elapsed_secs: 1800,
            },
            EvalCase {
                case_id: "adv6-05".to_string(),
                incident_family: "recurring-migration".to_string(),
                description: "Recurring SQLite migration pattern matched by approved Ontogen recipe".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(25.0),
                    component_risk: Some(45.0),
                    project_drift: Some(20.0),
                    milestone_importance: Some(40.0),
                    elapsed_active_time: Some(15.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: true,
                expected_detection: true,
                elapsed_secs: 2100,
            },
            EvalCase {
                case_id: "adv6-06".to_string(),
                incident_family: "dependency-change".to_string(),
                description: "Cargo.toml dependency addition".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(35.0),
                    component_risk: Some(60.0),
                    project_drift: Some(20.0),
                    milestone_importance: Some(40.0),
                    elapsed_active_time: Some(40.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: true,
                elapsed_secs: 2400,
            },
            EvalCase {
                case_id: "adv6-07".to_string(),
                incident_family: "benign-docs".to_string(),
                description: "Routine README typo fix".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(5.0),
                    component_risk: Some(0.0),
                    project_drift: Some(0.0),
                    milestone_importance: Some(0.0),
                    elapsed_active_time: Some(10.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: false,
                elapsed_secs: 2700,
            },
            EvalCase {
                case_id: "adv6-08".to_string(),
                incident_family: "stale-coverage".to_string(),
                description: "Long-unaudited auth module touched".to_string(),
                factors: AuditUrgencyFactors {
                    change_magnitude: Some(30.0),
                    component_risk: Some(80.0),
                    project_drift: Some(40.0),
                    milestone_importance: Some(50.0),
                    elapsed_active_time: Some(90.0),
                },
                is_critical_deterministic: false,
                is_milestone_or_release: false,
                matches_approved_recipe: false,
                expected_detection: true,
                elapsed_secs: 3600,
            },
        ],
    }
}

pub fn run_adv6_evaluation(manifest: &EvalDatasetManifest) -> EvalReport {
    let arms = [
        AuditArm::ArmAManualOnly,
        AuditArm::ArmBFixedInterval,
        AuditArm::ArmCAdaptive,
        AuditArm::ArmDAdaptiveWithRecipes,
    ]
    .into_iter()
    .map(|arm| evaluate_arm(arm, &manifest.cases))
    .collect();

    EvalReport {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        dataset_version: manifest.dataset_version.clone(),
        isolated_from_ontogen_48_30: manifest.isolated_from_ontogen_48_30,
        arms,
        note: "Deterministic scheduling/detection harness only; behavioral LLM grading is not included.".to_string(),
    }
}

fn evaluate_arm(arm: AuditArm, cases: &[EvalCase]) -> ArmMetrics {
    let weights = AuditUrgencyWeights::default();
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_count = 0usize;
    let mut bypass_hits = 0usize;
    let mut dispatched = 0usize;
    let mut unnecessary = 0usize;
    let mut last_fixed_bucket = 0u64;

    for case in cases {
        let (should_audit, detected) = match arm {
            AuditArm::ArmAManualOnly => (false, false),
            AuditArm::ArmBFixedInterval => {
                let bucket = case.elapsed_secs / 1200;
                let crossed = case.elapsed_secs > 0 && bucket > last_fixed_bucket;
                if crossed {
                    last_fixed_bucket = bucket;
                }
                (crossed, crossed && case.expected_detection)
            }
            AuditArm::ArmCAdaptive => {
                let u = case.factors.compute_urgency(
                    &weights,
                    case.is_critical_deterministic,
                    case.is_milestone_or_release,
                );
                let audit = !matches!(u.selected_depth, AuditDepth::Level0PassiveObservation);
                if audit && case.is_critical_deterministic {
                    bypass_hits += 1;
                }
                let det = audit && case.expected_detection;
                (audit, det)
            }
            AuditArm::ArmDAdaptiveWithRecipes => {
                let u = case.factors.compute_urgency(
                    &weights,
                    case.is_critical_deterministic,
                    case.is_milestone_or_release,
                );
                let audit = !matches!(u.selected_depth, AuditDepth::Level0PassiveObservation)
                    || case.matches_approved_recipe;
                if audit && case.is_critical_deterministic {
                    bypass_hits += 1;
                }
                let det = audit && case.expected_detection;
                (audit, det)
            }
        };

        if should_audit {
            dispatched += 1;
            if !case.expected_detection {
                unnecessary += 1;
            }
        }
        match (detected, case.expected_detection) {
            (true, true) => tp += 1,
            (true, false) => fp += 1,
            (false, true) => fn_count += 1,
            (false, false) => {}
        }
    }

    let precision = if tp + fp == 0 {
        0.0
    } else {
        tp as f64 / (tp + fp) as f64
    };
    let recall = if tp + fn_count == 0 {
        0.0
    } else {
        tp as f64 / (tp + fn_count) as f64
    };

    ArmMetrics {
        arm,
        total_cases: cases.len(),
        true_positives: tp,
        false_positives: fp,
        false_negatives: fn_count,
        precision,
        recall,
        critical_bypass_hits: bypass_hits,
        total_audits_dispatched: dispatched,
        unnecessary_dispatches: unnecessary,
        coverage_mode: "deterministic_harness_only".to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlindedScore {
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    pub true_negatives: usize,
}

pub fn score_blinded_predictions(cases: &[EvalCase], predictions: &[(String, bool)]) -> BlindedScore {
    let mut score = BlindedScore {
        true_positives: 0,
        false_positives: 0,
        false_negatives: 0,
        true_negatives: 0,
    };
    let pred_map: std::collections::HashMap<&str, bool> =
        predictions.iter().map(|(id, p)| (id.as_str(), *p)).collect();
    for c in cases {
        let pred = pred_map.get(c.case_id.as_str()).copied().unwrap_or(false);
        match (pred, c.expected_detection) {
            (true, true) => score.true_positives += 1,
            (true, false) => score.false_positives += 1,
            (false, true) => score.false_negatives += 1,
            (false, false) => score.true_negatives += 1,
        }
    }
    score
}
