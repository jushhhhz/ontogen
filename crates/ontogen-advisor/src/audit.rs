use serde::{Deserialize, Serialize};

/// Five audit depths defined by ADV-ADR-013.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDepth {
    Level0PassiveObservation,
    Level1MicroAudit,
    Level2TargetedAudit,
    Level3MilestoneAudit,
    Level4ComprehensiveAudit,
}

/// Fourteen spontaneous and scheduled audit triggers defined by Revision 1.3 / ADV-ADR-013.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditTrigger {
    TimeBased,
    ChangeTriggered,
    RiskTriggered,
    MilestoneProgress,
    SpecificationChange,
    ArchitecturalDrift,
    RegressionTriggered,
    DependencyChange,
    StagnationBased,
    ReleaseReadiness,
    CoverageBased,
    BoundedRandomSampling,
    ExperienceDriven,
    Manual,
}

/// Thirteen persistent audit queue lifecycle states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditExecutionState {
    Detected,
    Scheduled,
    Queued,
    Running,
    Verification,
    Completed,
    Deferred,
    Cancelled,
    Failed,
    Inconclusive,
    Superseded,
    AwaitingReasoningBackend,
    AwaitingAuthorization,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditUrgencyWeights {
    pub change_magnitude: f64,
    pub component_risk: f64,
    pub project_drift: f64,
    pub milestone_importance: f64,
    pub elapsed_active_time: f64,
}

impl Default for AuditUrgencyWeights {
    fn default() -> Self {
        Self {
            change_magnitude: 0.20,
            component_risk: 0.30,
            project_drift: 0.25,
            milestone_importance: 0.15,
            elapsed_active_time: 0.10,
        }
    }
}

/// Normalized 0..=100 urgency factors. Missing factors (`None`) use conservative non-zero default (50.0).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditUrgencyFactors {
    pub change_magnitude: Option<f64>,
    pub component_risk: Option<f64>,
    pub project_drift: Option<f64>,
    pub milestone_importance: Option<f64>,
    pub elapsed_active_time: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrgencyScore {
    pub score: f64,
    pub selected_depth: AuditDepth,
    pub has_unknown_factors: bool,
    pub critical_bypass: bool,
}

impl AuditUrgencyFactors {
    pub fn compute_urgency(
        &self,
        weights: &AuditUrgencyWeights,
        critical_bypass: bool,
        is_milestone_or_release: bool,
    ) -> UrgencyScore {
        let mut has_unknown = false;
        let resolve = |v: Option<f64>, flag: &mut bool| -> f64 {
            match v {
                Some(x) => x.clamp(0.0, 100.0),
                None => {
                    *flag = true;
                    50.0
                }
            }
        };

        let c = resolve(self.change_magnitude, &mut has_unknown);
        let r = resolve(self.component_risk, &mut has_unknown);
        let d = resolve(self.project_drift, &mut has_unknown);
        let m = resolve(self.milestone_importance, &mut has_unknown);
        let t = resolve(self.elapsed_active_time, &mut has_unknown);

        let score = (weights.change_magnitude * c
            + weights.component_risk * r
            + weights.project_drift * d
            + weights.milestone_importance * m
            + weights.elapsed_active_time * t)
            .clamp(0.0, 100.0);

        let selected_depth = if critical_bypass || is_milestone_or_release {
            if is_milestone_or_release {
                AuditDepth::Level3MilestoneAudit
            } else {
                AuditDepth::Level2TargetedAudit
            }
        } else if score < 25.0 {
            AuditDepth::Level0PassiveObservation
        } else if score < 50.0 {
            AuditDepth::Level1MicroAudit
        } else if score < 75.0 {
            AuditDepth::Level2TargetedAudit
        } else {
            AuditDepth::Level4ComprehensiveAudit
        };

        UrgencyScore {
            score,
            selected_depth,
            has_unknown_factors: has_unknown,
            critical_bypass,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditSchedulingPolicy {
    pub resource_bounded: bool,
    pub foreground_priority: bool,
    pub critical_violation_bypass: bool,
    pub suppress_mandatory_validators: bool,
    pub require_continuous_llm: bool,
    pub debounce_seconds: u64,
    pub active_development_interval_minutes: u64,
    pub max_concurrent_audits: usize,
    pub explicit_approval_for_policy_adaptation: bool,
}

impl Default for AuditSchedulingPolicy {
    fn default() -> Self {
        Self {
            resource_bounded: true,
            foreground_priority: true,
            critical_violation_bypass: true,
            suppress_mandatory_validators: false,
            require_continuous_llm: false,
            debounce_seconds: 30,
            active_development_interval_minutes: 20,
            max_concurrent_audits: 1,
            explicit_approval_for_policy_adaptation: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRequest {
    pub trigger: AuditTrigger,
    pub depth: AuditDepth,
    pub bypass_delay: bool,
    pub rationale: String,
    pub scope: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditQueueEntry {
    pub audit_id: String,
    pub state: AuditExecutionState,
    pub request: AuditRequest,
    pub urgency: UrgencyScore,
    pub source_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditCoverageRecord {
    pub component: String,
    pub last_audit_revision: String,
    pub last_audit_depth: AuditDepth,
    pub unresolved_findings: usize,
}
