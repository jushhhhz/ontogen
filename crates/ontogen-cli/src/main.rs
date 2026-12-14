use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use ontogen_core::DEFAULT_WORKFLOW;
use ontogen_core::commands::{
    cmd_approve, cmd_doctor, cmd_evaluate, cmd_export_active, cmd_feedback, cmd_history,
    cmd_import_active, cmd_propose, cmd_review, cmd_rollback, cmd_run_eval, cmd_status,
    cmd_suite_register, cmd_suite_show,
};
use ontogen_core::db::{
    backup_registry, open_ro_registry, open_rw_registry, restore_registry,
};
use ontogen_core::error::{OntogenError, Result};
use ontogen_core::mechanical::{
    cmd_hook_stop, cmd_init, cmd_record_run, cmd_suggest_globs, cmd_telemetry,
    cmd_verify_behavioral, cmd_verify_mechanical,
};
use ontogen_core::workspace::resolve_workspace;
use ontogen_inference::standalone_db::{cmd_memory_list, cmd_memory_retire, cmd_remember};
use ontogen_inference::verify::cmd_verify as cmd_verify_local;
use serde_json::{Value, json};

#[derive(Parser)]
#[command(name = "ontogen", version = ontogen_core::VERSION, about = "Ontogen unified CLI and stdio MCP server.")]
struct Cli {
    #[arg(long, global = true, help = "Project checkout root (auto-discovers .ontogen/ or .git/ if omitted)")]
    workspace: Option<PathBuf>,

    #[arg(long, help = "Run as a stdio MCP server")]
    mcp: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run trusted unittest code on disposable Python-only copies, checking up to eight mutations.
    Probe,
    Status {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        all_workflows: bool,
        #[arg(long, num_args = 0..)]
        changed: Option<Vec<String>>,
    },
    Doctor {
        #[arg(long, default_value = "antigravity")]
        host: String,
    },
    Feedback {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, default_value = "antigravity")]
        host: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Propose {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        baseline: String,
        #[arg(long)]
        feedback: String,
        #[arg(long)]
        diagnosis: String,
        #[arg(long)]
        recipe: PathBuf,
        #[arg(long, num_args = 1.., default_values_t = vec!["*".to_string()])]
        applies_to: Vec<String>,
        #[arg(long)]
        allow_long: bool,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Evaluate {
        candidate: String,
        #[arg(long)]
        report: PathBuf,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(name = "run-eval")]
    RunEval {
        candidate: String,
        #[arg(long)]
        suite: String,
        #[arg(long)]
        baseline_dir: PathBuf,
        #[arg(long)]
        candidate_dir: PathBuf,
        #[arg(long, default_value = "antigravity")]
        host: String,
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        #[arg(long, default_value = "Automated isolated paired suite run")]
        setup: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Suite {
        #[command(subcommand)]
        sub: SuiteCommands,
    },
    Review {
        candidate: String,
    },
    Approve {
        candidate: String,
        evaluation: String,
        #[arg(long)]
        export: bool,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Rollback {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        export: bool,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(name = "export-active")]
    ExportActive {
        #[arg(long)]
        output: Option<PathBuf>,
    },
    #[command(name = "import-active")]
    ImportActive {
        #[arg(long = "from")]
        source: Option<PathBuf>,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Backup {
        #[arg(long)]
        to: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// Disabled for memory safety (MEM-016). All restore requests are refused.
    Restore {
        #[arg(long = "from")]
        source: PathBuf,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(long)]
        no_safety_backup: bool,
    },
    History {
        #[arg(long)]
        workflow: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Verify(VerifyArgs),
    #[command(name = "record-run")]
    RecordRun {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        recipe_id: Option<String>,
        #[arg(long, num_args = 0..)]
        changed: Vec<String>,
        #[arg(long)]
        caught_defect: bool,
        #[arg(long)]
        mechanical_passed: bool,
        #[arg(long, default_value_t = 0)]
        elapsed_ms: u64,
        #[arg(long, default_value = "")]
        note: String,
    },
    Telemetry {
        #[arg(long)]
        workflow: Option<String>,
    },
    Init {
        #[arg(long)]
        preset: String,
        #[arg(long)]
        export: bool,
    },
    #[command(name = "suggest-globs")]
    SuggestGlobs,
    Hook {
        #[command(subcommand)]
        sub: HookCommands,
    },
    Remember {
        correction_id: String,
        #[arg(long)]
        instruction: String,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, num_args = 1.., default_values_t = vec!["*".to_string()])]
        applies_to: Vec<String>,
        #[arg(long)]
        family: Option<String>,
        #[arg(long, requires = "decision_value", value_parser = ["export-format"])]
        decision_key: Option<String>,
        #[arg(long, requires = "decision_key", value_parser = ["csv", "json"])]
        decision_value: Option<String>,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Memory {
        #[command(subcommand)]
        sub: MemoryCommands,
    },
}

#[derive(Args)]
struct VerifyArgs {
    #[arg(long, default_value = DEFAULT_WORKFLOW)]
    workflow: String,
    #[arg(long, num_args = 0..)]
    changed: Option<Vec<String>>,
    #[arg(long)]
    record_receipt: bool,
    #[command(subcommand)]
    sub: Option<VerifySubcommand>,
}

#[derive(Subcommand)]
enum VerifySubcommand {
    /// Run deterministic mechanical checks and return behavioral rubric
    Mechanical {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, num_args = 0..)]
        changed: Option<Vec<String>>,
        #[arg(long)]
        record_receipt: bool,
    },
    /// Return active behavioral rubric without running mechanical checks or local LLM
    Behavioral {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, num_args = 0..)]
        changed: Option<Vec<String>>,
    },
    /// Run explicit Ring 1 local llama.cpp verification
    Local {
        #[arg(long)]
        task: String,
        #[arg(long)]
        diff: Option<PathBuf>,
        #[arg(long)]
        log: Option<PathBuf>,
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, num_args = 0..)]
        changed: Vec<String>,
        /// Output path for keyed memory decisions. Repeat for multiple outputs.
        #[arg(long = "output-target", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        output_targets: Vec<String>,
        #[arg(long)]
        model: Option<PathBuf>,
        #[arg(long)]
        llama_bin: Option<PathBuf>,
        #[arg(long)]
        server_url: Option<String>,
        #[arg(long, default_value_t = 2048)]
        ctx_size: usize,
        #[arg(long, default_value_t = 350)]
        max_tokens: usize,
        #[arg(long)]
        no_memory: bool,
        /// Choose an active applicable memory for this run only.
        #[arg(long, conflicts_with = "no_memory")]
        memory_override: Option<String>,
        /// Select the declared path affected by a keyed memory override.
        #[arg(long, requires = "memory_override")]
        memory_override_path: Option<String>,
    },
    /// Run combined mechanical + optional local LLM verification (mechanical failures never overridden)
    Hybrid {
        #[arg(long)]
        backend: Option<String>,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long, num_args = 0..)]
        changed: Option<Vec<String>>,
        #[arg(long)]
        record_receipt: bool,
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        diff: Option<PathBuf>,
        #[arg(long)]
        log: Option<PathBuf>,
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        /// Output path for keyed memory decisions. Repeat for multiple outputs.
        #[arg(long = "output-target", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        output_targets: Vec<String>,
        #[arg(long)]
        model: Option<PathBuf>,
        #[arg(long)]
        llama_bin: Option<PathBuf>,
        #[arg(long)]
        server_url: Option<String>,
        #[arg(long, default_value_t = 2048)]
        ctx_size: usize,
        #[arg(long, default_value_t = 350)]
        max_tokens: usize,
        #[arg(long)]
        no_memory: bool,
        /// Choose an active applicable memory for this run only.
        #[arg(long, conflicts_with = "no_memory")]
        memory_override: Option<String>,
        /// Select the declared path affected by a keyed memory override.
        #[arg(long, requires = "memory_override")]
        memory_override_path: Option<String>,
    },
}

#[derive(Subcommand)]
enum HookCommands {
    Stop,
}

#[derive(Subcommand)]
enum MemoryCommands {
    /// Inspect stored memory origins without repairs, migrations or eligibility changes.
    Doctor {
        /// Preview current, compatibility and strict selection without enforcement.
        #[arg(long)]
        compare_eligibility: bool,
        #[arg(long, requires = "compare_eligibility")]
        workflow: Option<String>,
        #[arg(long, requires = "compare_eligibility")]
        changed: Vec<String>,
        #[arg(long, requires = "compare_eligibility")]
        output_target: Vec<String>,
        #[arg(long, requires = "compare_eligibility")]
        memory_override: Option<String>,
        #[arg(long, requires = "memory_override")]
        memory_override_path: Option<String>,
    },
    List {
        #[arg(long)]
        workflow: Option<String>,
        #[arg(long)]
        include_retired: bool,
    },
    Retire {
        memory_id: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long)]
        operation_id: Option<String>,
    },
}

#[derive(Subcommand)]
enum SuiteCommands {
    Register {
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Show {
        suite_id: String,
    },
}

fn run(cli: Cli) -> Result<Value> {
    if let Some(Commands::Hook { sub: HookCommands::Stop }) = cli.command {
        let mut buf = String::new();
        let _ = std::io::stdin().read_to_string(&mut buf);
        return Ok(cmd_hook_stop(&buf));
    }

    let cmd = cli
        .command
        .ok_or_else(|| OntogenError::new("Subcommand required (or pass --mcp)."))?;
    // Restore is refusal-only, even when no workspace exists or can be discovered.
    let (workspace, source) = if matches!(&cmd, Commands::Restore { .. }) {
        (cli.workspace.unwrap_or_default(), "unused")
    } else {
        resolve_workspace(cli.workspace.as_deref())?
    };

    match cmd {
        Commands::Probe => Ok(ontogen_core::review::probe(&workspace)),
        Commands::Status { workflow, all_workflows, changed } => {
            let db = open_ro_registry(&workspace)?;
            cmd_status(&db, &workspace, &workflow, all_workflows, changed.as_deref())
        }
        Commands::Doctor { host } => cmd_doctor(&workspace, source, &host),
        Commands::Feedback { workflow, host, summary, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_feedback(&db, &workflow, &host, &summary, operation_id.as_deref())?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::Propose { workflow, baseline, feedback, diagnosis, recipe, applies_to, allow_long, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_propose(
                &db,
                &workspace,
                &workflow,
                &baseline,
                &feedback,
                &diagnosis,
                &recipe,
                &applies_to,
                allow_long,
                operation_id.as_deref(),
            )?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::Evaluate { candidate, report, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_evaluate(&db, &candidate, &report, operation_id.as_deref())?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::RunEval { candidate, suite, baseline_dir, candidate_dir, host, timeout, setup, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_run_eval(
                &db,
                &candidate,
                &suite,
                &baseline_dir,
                &candidate_dir,
                &host,
                timeout,
                &setup,
                operation_id.as_deref(),
            )?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::Suite { sub } => match sub {
            SuiteCommands::Register { file, workflow, operation_id } => {
                let db = open_rw_registry(&workspace)?;
                db.execute_batch("BEGIN IMMEDIATE")?;
                let res = cmd_suite_register(&db, &workflow, &file, operation_id.as_deref())?;
                db.execute_batch("COMMIT")?;
                Ok(res)
            }
            SuiteCommands::Show { suite_id } => {
                let db = open_ro_registry(&workspace)?;
                cmd_suite_show(&db, &suite_id)
            }
        },
        Commands::Review { candidate } => {
            let db = open_ro_registry(&workspace)?;
            cmd_review(&db, &workspace, &candidate)
        }
        Commands::Approve { candidate, evaluation, export, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_approve(&db, &workspace, &candidate, &evaluation, export, operation_id.as_deref())?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::Rollback { workflow, revision, to, reason, export, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_rollback(&db, &workspace, &workflow, &revision, &to, &reason, export, operation_id.as_deref())?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::ExportActive { output } => {
            let db = open_ro_registry(&workspace)?;
            cmd_export_active(&db, &workspace, output.as_deref())
        }
        Commands::ImportActive { source: from_path, operation_id } => {
            let db = open_rw_registry(&workspace)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let res = cmd_import_active(&db, &workspace, from_path.as_deref(), operation_id.as_deref())?;
            db.execute_batch("COMMIT")?;
            Ok(res)
        }
        Commands::Backup { to, overwrite } => backup_registry(&workspace, &to, overwrite),
        Commands::Restore { source: from_path, sha256, no_safety_backup } => {
            restore_registry(&workspace, &from_path, sha256.as_deref(), no_safety_backup)
        }
        Commands::History { workflow, limit } => {
            let db = open_ro_registry(&workspace)?;
            cmd_history(&db, workflow.as_deref(), limit)
        }
        Commands::Verify(args) => match args.sub {
            None => cmd_verify_mechanical(&workspace, &args.workflow, args.changed.as_deref(), args.record_receipt),
            Some(VerifySubcommand::Mechanical { workflow, changed, record_receipt }) => {
                cmd_verify_mechanical(&workspace, &workflow, changed.as_deref(), record_receipt)
            }
            Some(VerifySubcommand::Behavioral { workflow, changed }) => {
                cmd_verify_behavioral(&workspace, &workflow, changed.as_deref())
            }
            Some(VerifySubcommand::Local { task, diff, log, files, workflow, changed, model, llama_bin, server_url, ctx_size, max_tokens, no_memory, memory_override, memory_override_path, output_targets }) => {
                cmd_verify_local(
                    &workspace,
                    &workflow,
                    &task,
                    diff.as_deref(),
                    log.as_deref(),
                    &files,
                    &changed,
                    &output_targets,
                    model.as_deref(),
                    llama_bin.as_deref(),
                    server_url.as_deref(),
                    ctx_size,
                    max_tokens,
                    no_memory,
                    memory_override.as_deref(),
                    memory_override_path.as_deref(),
                )
            }
            Some(VerifySubcommand::Hybrid { backend, workflow, changed, record_receipt, task, diff, log, files, model, llama_bin, server_url, ctx_size, max_tokens, no_memory, memory_override, memory_override_path, output_targets }) => {
                if memory_override.is_some() && backend.as_deref() != Some("local") {
                    return Err(OntogenError::new("--memory-override requires --backend local in hybrid mode."));
                }
                if !output_targets.is_empty() && backend.as_deref() != Some("local") {
                    return Err(OntogenError::new("--output-target requires --backend local in hybrid mode."));
                }
                let mech = cmd_verify_mechanical(&workspace, &workflow, changed.as_deref(), record_receipt)?;
                let mech_ok = mech.get("all_mechanical_passed").and_then(|x| x.as_bool()).unwrap_or(false);
                match backend.as_deref() {
                    None => Ok(json!({
                        "mode": "hybrid",
                        "backend": null,
                        "mechanical": mech,
                        "local": Value::Null,
                        "overall_passed": mech_ok,
                    })),
                    Some("local") => {
                        let task_str = task.ok_or_else(|| OntogenError::new("`--task` is required when `--backend local` is specified."))?;
                        let ch = changed.unwrap_or_default();
                        let local = cmd_verify_local(
                            &workspace,
                            &workflow,
                            &task_str,
                            diff.as_deref(),
                            log.as_deref(),
                            &files,
                            &ch,
                            &output_targets,
                            model.as_deref(),
                            llama_bin.as_deref(),
                            server_url.as_deref(),
                            ctx_size,
                            max_tokens,
                            no_memory,
                            memory_override.as_deref(),
                            memory_override_path.as_deref(),
                        )?;
                        let local_ok = local_supported(&local);
                        Ok(json!({
                            "mode": "hybrid",
                            "backend": "local",
                            "mechanical": mech,
                            "local": local,
                            "overall_passed": mech_ok && local_ok,
                        }))
                    }
                    Some(other) => Err(OntogenError::new(format!(
                        "Unsupported hybrid backend '{other}'. Supported: local."
                    ))),
                }
            }
        },
        Commands::RecordRun { workflow, recipe_id, changed, caught_defect, mechanical_passed, elapsed_ms, note } => {
            cmd_record_run(&workspace, &workflow, recipe_id.as_deref(), &changed, caught_defect, mechanical_passed, elapsed_ms, &note)
        }
        Commands::Telemetry { workflow } => cmd_telemetry(&workspace, workflow.as_deref()),
        Commands::Init { preset, export } => cmd_init(&workspace, &preset, export),
        Commands::SuggestGlobs => cmd_suggest_globs(&workspace),
        Commands::Hook { .. } => unreachable!(),
        Commands::Remember { correction_id, instruction, workflow, applies_to, family, decision_key, decision_value, operation_id } => {
            cmd_remember(
                &workspace,
                &correction_id,
                &instruction,
                &workflow,
                &applies_to,
                family.as_deref(),
                decision_key.as_deref().zip(decision_value.as_deref()),
                operation_id.as_deref(),
            )
        }
        Commands::Memory { sub } => match sub {
            MemoryCommands::Doctor { compare_eligibility, workflow, changed, output_target, memory_override, memory_override_path } => {
                use ontogen_inference::memory_doctor::{self, Context};
                if compare_eligibility {
                    memory_doctor::compare(&workspace, Context {
                        workflow: workflow.as_deref().unwrap_or(DEFAULT_WORKFLOW),
                        changed: &changed,
                        outputs: &output_target,
                        choice: memory_override.as_deref(),
                        choice_path: memory_override_path.as_deref(),
                    })
                } else {
                    memory_doctor::inspect(&workspace)
                }
            }
            MemoryCommands::List { workflow, include_retired } => {
                cmd_memory_list(&workspace, workflow.as_deref(), include_retired)
            }
            MemoryCommands::Retire { memory_id, reason, operation_id } => {
                if operation_id.is_some() {
                    return Err(OntogenError::new("replay_unverifiable: retirement operation IDs require durable receipts and are not supported by schema v2."));
                }
                cmd_memory_retire(&workspace, &memory_id, reason.as_deref().unwrap_or("Retired by user"))
            }
        },
    }
}

fn local_supported(local: &Value) -> bool {
    local["valid_spans"] == true && local["result"]["verdict"] == "supported"
}

fn verify_failed(val: &Value) -> bool {
    matches!(val["decision"].as_str(), Some("failed" | "error"))
        || val["overall_passed"] == false
        || (val.get("valid_spans").is_some() && !local_supported(val))
}

#[test]
fn local_contract() {
    let mut value = json!({"valid_spans":true,"result":{"verdict":"supported"}});
    assert!(local_supported(&value));
    value["valid_spans"] = json!(false);
    assert!(!local_supported(&value));
    assert!(!local_supported(&json!({"verdict":"supported"})));
    assert!(!local_supported(&json!({"valid_spans":true,"result":{"verdict":"contradicted"}})));
}

#[test]
fn verify_failed_contract() {
    assert!(verify_failed(&json!({"decision": "failed"})));
    assert!(verify_failed(&json!({"decision": "error"})));
    assert!(!verify_failed(&json!({"decision": "passed"})));
    assert!(verify_failed(&json!({"overall_passed": false})));
    assert!(!verify_failed(&json!({"overall_passed": true})));
    assert!(verify_failed(&json!({"valid_spans": false, "result": {"verdict": "supported"}})));
    assert!(verify_failed(&json!({"valid_spans": true, "result": {"verdict": "contradicted"}})));
    assert!(!verify_failed(&json!({"valid_spans": true, "result": {"verdict": "supported"}})));
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let restoring = matches!(&cli.command, Some(Commands::Restore { .. }));
    if cli.mcp && !restoring {
        if let Err(e) = ontogen_mcp::serve_stdio() {
            eprintln!("MCP error: {e}");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    let verifying = matches!(&cli.command, Some(Commands::Verify(_) | Commands::Probe));
    match run(cli) {
        Ok(val) => {
            println!("{}", serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string()));
            if verifying && verify_failed(&val) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(refusal) if restoring => {
            println!("{refusal}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::from(2)
        }
    }
}
