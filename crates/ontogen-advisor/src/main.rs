use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ontogen_advisor::audit::{AuditDepth, AuditSchedulingPolicy};
use ontogen_advisor::changelog::{append_journal_event, detect_git_change_event, reconcile_changelog};
use ontogen_advisor::discovery::discover_project;
use ontogen_advisor::eval::{default_adv6_fixture_manifest, run_adv6_evaluation};
use ontogen_advisor::ontogen_bridge::{propose_qualified_experience, run_ontogen_verification};
use ontogen_advisor::queue::{
    dispatch_next_audit, is_paused, read_queue, run_hook_stop, set_paused,
};
use ontogen_core::DEFAULT_WORKFLOW;
use ontogen_advisor::report::render_markdown_report;
use ontogen_advisor::{AssessOptions, assess_workspace};

#[derive(Parser)]
#[command(name = "ontogen-advisor", version = env!("CARGO_PKG_VERSION"), about = "Ontogen Advisor CLI (ADV-1 MVP)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Assess {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        write_checkpoint: bool,
    },
    Quick {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        json: bool,
    },
    Specs {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    Roadmap {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    Status {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    Changelog {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        reconcile: bool,
        #[arg(long)]
        record_change: bool,
    },
    Audit {
        #[arg(value_name = "ACTION")]
        action: String,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    Hook {
        #[arg(value_name = "EVENT")]
        event: String,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    Verify {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        record_receipt: bool,
    },
    Learn {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        diagnosis: String,
        #[arg(long)]
        recipe: PathBuf,
        #[arg(long, num_args = 1.., default_values_t = vec!["*".to_string()])]
        applies_to: Vec<String>,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Eval {
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut exit_code = ExitCode::SUCCESS;
    let res = match cli.command {
        Commands::Assess {
            workspace,
            json,
            write_checkpoint,
        } => run_assess(&workspace, json, write_checkpoint, AuditDepth::Level2TargetedAudit),
        Commands::Quick { workspace, json } => {
            run_assess(&workspace, json, false, AuditDepth::Level1MicroAudit)
        }
        Commands::Specs { workspace } => run_assess(&workspace, true, false, AuditDepth::Level2TargetedAudit),
        Commands::Roadmap { workspace } => run_assess(&workspace, true, false, AuditDepth::Level3MilestoneAudit),
        Commands::Status { workspace } => run_assess(&workspace, true, false, AuditDepth::Level0PassiveObservation),
        Commands::Changelog {
            workspace,
            reconcile,
            record_change,
        } => run_changelog(&workspace, reconcile, record_change),
        Commands::Audit { action, workspace } => run_audit_cmd(&action, &workspace),
        Commands::Hook { event, workspace } => run_hook_cmd(&event, &workspace),
        Commands::Verify {
            workspace,
            workflow,
            record_receipt,
        } => {
            let receipt = run_ontogen_verification(&workspace, &workflow, None, record_receipt);
            if matches!(receipt.decision.as_str(), "failed" | "error") {
                exit_code = ExitCode::FAILURE;
            }
            serde_json::to_string_pretty(&receipt)
                .map(|s| println!("{s}"))
                .map_err(Into::into)
        }
        Commands::Learn {
            workspace,
            workflow,
            summary,
            diagnosis,
            recipe,
            applies_to,
            operation_id,
        } => propose_qualified_experience(
            &workspace,
            &workflow,
            &summary,
            &diagnosis,
            &recipe,
            &applies_to,
            operation_id.as_deref(),
        )
        .and_then(|res| {
            serde_json::to_string_pretty(&res)
                .map(|s| println!("{s}"))
                .map_err(Into::into)
        }),
        Commands::Eval { json } => {
            let report = run_adv6_evaluation(&default_adv6_fixture_manifest());
            if json {
                serde_json::to_string_pretty(&report)
                    .map(|s| println!("{s}"))
                    .map_err(Into::into)
            } else {
                println!("# ADV-6 Deterministic Evaluation ({})\n", report.dataset_version);
                println!("- **Isolated from Ontogen 48/30:** `{}`", report.isolated_from_ontogen_48_30);
                println!("- **Note:** {}\n", report.note);
                println!("| Arm | TP | FP | FN | Precision | Recall | Critical Bypass | Dispatched |");
                println!("|---|---:|---:|---:|---:|---:|---:|---:|");
                for a in &report.arms {
                    println!(
                        "| `{:?}` | {} | {} | {} | {:.2} | {:.2} | {} | {} |",
                        a.arm, a.true_positives, a.false_positives, a.false_negatives, a.precision, a.recall, a.critical_bypass_hits, a.total_audits_dispatched
                    );
                }
                Ok(())
            }
        }
    };

    match res {
        Ok(()) => exit_code,
        Err(e) => {
            eprintln!("ontogen-advisor error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_assess(
    workspace: &PathBuf,
    json: bool,
    write_checkpoint: bool,
    depth: AuditDepth,
) -> ontogen_advisor::Result<()> {
    let bundle = assess_workspace(
        workspace,
        &AssessOptions {
            depth,
            write_checkpoint,
            quick: matches!(depth, AuditDepth::Level1MicroAudit),
        },
    )?;

    if json {
        println!("{}", serde_json::to_string_pretty(&bundle)?);
    } else {
        print!("{}", render_markdown_report(&bundle));
    }
    Ok(())
}

fn run_changelog(workspace: &PathBuf, reconcile: bool, record_change: bool) -> ontogen_advisor::Result<()> {
    let mut recorded = false;
    if record_change {
        if let Some(ev) = detect_git_change_event(workspace, "cli-changelog")? {
            recorded = append_journal_event(workspace, ev)?;
        }
    }
    let res = if reconcile {
        Some(reconcile_changelog(workspace)?)
    } else {
        None
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "recorded": recorded,
            "reconciled": res
        }))?
    );
    Ok(())
}

fn run_audit_cmd(action: &str, workspace: &PathBuf) -> ontogen_advisor::Result<()> {
    let out = match action {
        "pause" => serde_json::to_value(set_paused(workspace, true)?)?,
        "resume" => serde_json::to_value(set_paused(workspace, false)?)?,
        "queue" => serde_json::to_value(read_queue(workspace)?)?,
        "dispatch" => {
            let disc = discover_project(workspace)?;
            let rev = ontogen_advisor::queue::composite_revision(&disc);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let rec = dispatch_next_audit(workspace, &rev, now, &AuditSchedulingPolicy::default())?;
            serde_json::to_value(rec)?
        }
        _ => serde_json::json!({
            "paused": is_paused(workspace)?,
            "queued_count": read_queue(workspace)?.len()
        }),
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

fn run_hook_cmd(event: &str, workspace: &PathBuf) -> ontogen_advisor::Result<()> {
    if event == "stop" {
        let out = run_hook_stop(workspace)?;
        println!("{}", serde_json::to_string(&out)?);
    }
    Ok(())
}
