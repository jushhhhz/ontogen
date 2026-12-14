use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ontogen_core::DEFAULT_WORKFLOW;
use ontogen_core::commands::{
    check_ro_db_valid, cmd_approve, cmd_doctor, cmd_evaluate, cmd_export_active, cmd_feedback,
    cmd_history, cmd_import_active, cmd_propose, cmd_review, cmd_rollback, cmd_run_eval,
    cmd_status, cmd_suite_register, cmd_suite_show,
};
use ontogen_core::db::{
    backup_registry, ensure_schema, open_memory_schema, open_ro, open_rw, restore_registry,
};
use ontogen_core::error::{OntogenError, Result};
use ontogen_core::eval_grade::{
    cmd_eval_grade, cmd_eval_grade_file, cmd_eval_prepare_blind, cmd_eval_unblind,
    cmd_eval_validate_dataset,
};
use ontogen_core::standalone_db::{cmd_memory_list, cmd_memory_retire, cmd_remember};
use ontogen_core::verify::cmd_verify;
use ontogen_core::workspace::resolve_workspace;
use serde_json::Value;

#[derive(Parser)]
#[command(name = "ontogen", about = "Ontogen's local registry for project verification workflows.")]
struct Cli {
    #[arg(long, global = true, help = "Project checkout root (auto-discovers .ontogen/ or .git/ if omitted)")]
    workspace: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Show the active recipe and revision")]
    Status {
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        all_workflows: bool,
        #[arg(long, num_args = 0..)]
        changed: Option<Vec<String>>,
    },
    #[command(about = "Run read-only workspace and registry diagnostics")]
    Doctor {
        #[arg(long, default_value = "antigravity")]
        host: String,
    },
    #[command(about = "Record an authorized correction")]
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
    #[command(about = "Register an immutable candidate")]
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
    #[command(about = "Record paired evaluation evidence")]
    Evaluate {
        candidate: String,
        #[arg(long)]
        report: PathBuf,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(name = "run-eval", about = "Execute paired blind suite checks and record evaluation")]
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
    #[command(about = "Manage immutable evaluation suites")]
    Suite {
        #[command(subcommand)]
        sub: SuiteCommands,
    },
    #[command(about = "Show the exact recipe, diff, metrics, and evaluations")]
    Review {
        candidate: String,
    },
    #[command(about = "Activate a candidate after user review")]
    Approve {
        candidate: String,
        evaluation: String,
        #[arg(long)]
        export: bool,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(about = "Restore a previously active recipe")]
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
    #[command(name = "export-active", about = "Export active recipes to .ontogen/active.json")]
    ExportActive {
        #[arg(long)]
        output: Option<PathBuf>,
    },
    #[command(name = "import-active", about = "Import active recipes from .ontogen/active.json")]
    ImportActive {
        #[arg(long = "from")]
        source: Option<PathBuf>,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(about = "Create an online SQLite backup of registry.sqlite3")]
    Backup {
        #[arg(long)]
        to: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    #[command(about = "Verify and atomically restore registry.sqlite3 from a backup")]
    Restore {
        #[arg(long = "from")]
        source: PathBuf,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(long)]
        no_safety_backup: bool,
    },
    #[command(about = "Show recent events, newest first")]
    History {
        #[arg(long)]
        workflow: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    #[command(about = "Run standalone llama.cpp verification with GBNF 4-field schema")]
    Verify {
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
        #[arg(long, default_value = "8gb", help = "Hardware profile: auto, 8gb (1.5B), or 16gb (3B with 1.5B fallback)")]
        profile: String,
    },
    #[command(about = "Launch the local Ontogen conversational & verification web UI")]
    Ui {
        #[arg(long, default_value_t = 8787)]
        port: u16,
        #[arg(long, default_value = "auto")]
        profile: String,
        #[arg(long)]
        model: Option<PathBuf>,
        #[arg(long)]
        ui_dir: Option<PathBuf>,
        #[arg(long)]
        no_browser: bool,
    },
    #[command(about = "Promote a recorded feedback correction into a scoped memory")]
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
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(about = "Manage scoped standalone memories")]
    Memory {
        #[command(subcommand)]
        sub: MemoryCommands,
    },
    #[command(about = "Validate 48/30 datasets and run blinded A/B evaluation")]
    Eval {
        #[command(subcommand)]
        sub: EvalCommands,
    },
}

#[derive(Subcommand)]
enum EvalCommands {
    #[command(name = "validate-dataset", about = "Validate held-out (>=48) and retention (>=30) datasets")]
    ValidateDataset {
        #[arg(long)]
        held_out: PathBuf,
        #[arg(long)]
        retention: PathBuf,
    },
    #[command(name = "prepare-blind", about = "Create a randomized blinded A/B grading session")]
    PrepareBlind {
        #[arg(long)]
        suite: PathBuf,
        #[arg(long)]
        arm_a: PathBuf,
        #[arg(long)]
        arm_b: PathBuf,
        #[arg(long, default_value_t = 1729)]
        seed: u64,
    },
    #[command(about = "Record blinded human rubric grades")]
    Grade {
        #[arg(long)]
        session: String,
        #[arg(long)]
        case: Option<String>,
        #[arg(long)]
        left_pass: Option<bool>,
        #[arg(long)]
        right_pass: Option<bool>,
        #[arg(long)]
        left_false_supported: bool,
        #[arg(long)]
        right_false_supported: bool,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        grades_file: Option<PathBuf>,
    },
    #[command(about = "Unblind grades and compute exact McNemar p-value")]
    Unblind {
        #[arg(long)]
        session: String,
    },
}

#[derive(Subcommand)]
enum MemoryCommands {
    #[command(about = "List scoped memories")]
    List {
        #[arg(long)]
        workflow: Option<String>,
        #[arg(long)]
        include_retired: bool,
    },
    #[command(about = "Retire an active scoped memory")]
    Retire {
        memory_id: String,
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand)]
enum SuiteCommands {
    #[command(about = "Register an immutable suite")]
    Register {
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = DEFAULT_WORKFLOW)]
        workflow: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(about = "Show a registered suite")]
    Show {
        suite_id: String,
    },
}

fn is_write_command(cmd: &Commands) -> bool {
    matches!(
        cmd,
        Commands::Feedback { .. }
            | Commands::Propose { .. }
            | Commands::Evaluate { .. }
            | Commands::RunEval { .. }
            | Commands::Suite {
                sub: SuiteCommands::Register { .. }
            }
            | Commands::Approve { .. }
            | Commands::Rollback { .. }
            | Commands::ImportActive { .. }
    )
}

fn run(cli: Cli) -> Result<Value> {
    if let Commands::History { limit, .. } = &cli.command {
        if !(1..=1000).contains(limit) {
            return Err(OntogenError::new("--limit must be between 1 and 1000"));
        }
    }

    let (workspace, source) = resolve_workspace(cli.workspace.as_deref())?;

    if let Commands::Ui {
        port,
        profile,
        model,
        ui_dir,
        no_browser,
    } = cli.command
    {
        ontogen_core::ui_server::run_ui_server(
            workspace,
            port,
            &profile,
            model.as_deref(),
            ui_dir,
            !no_browser,
        )?;
        return Ok(serde_json::json!({ "status": "stopped" }));
    }

    match &cli.command {
        Commands::Doctor { host } => return cmd_doctor(&workspace, source, host),
        Commands::Backup { to, overwrite } => return backup_registry(&workspace, to, *overwrite),
        Commands::Restore {
            source: src,
            sha256,
            no_safety_backup,
        } => return restore_registry(&workspace, src, sha256.as_deref(), *no_safety_backup),
        Commands::Verify {
            task,
            diff,
            log,
            files,
            workflow,
            changed,
            model,
            llama_bin,
            server_url,
            ctx_size,
            max_tokens,
            no_memory,
            profile,
        } => {
            return cmd_verify(
                &workspace,
                workflow,
                task,
                diff.as_deref(),
                log.as_deref(),
                files,
                changed,
                model.as_deref(),
                llama_bin.as_deref(),
                server_url.as_deref(),
                *ctx_size,
                *max_tokens,
                *no_memory,
                profile,
            );
        }
        Commands::Remember {
            correction_id,
            instruction,
            workflow,
            applies_to,
            family,
            operation_id,
        } => {
            return cmd_remember(
                &workspace,
                correction_id,
                instruction,
                workflow,
                applies_to,
                family.as_deref(),
                operation_id.as_deref(),
            );
        }
        Commands::Memory { sub } => match sub {
            MemoryCommands::List {
                workflow,
                include_retired,
            } => return cmd_memory_list(&workspace, workflow.as_deref(), *include_retired),
            MemoryCommands::Retire { memory_id, reason } => {
                return cmd_memory_retire(&workspace, memory_id, reason);
            }
        },
        Commands::Eval { sub } => match sub {
            EvalCommands::ValidateDataset {
                held_out,
                retention,
            } => return cmd_eval_validate_dataset(held_out, retention),
            EvalCommands::PrepareBlind {
                suite,
                arm_a,
                arm_b,
                seed,
            } => return cmd_eval_prepare_blind(&workspace, suite, arm_a, arm_b, *seed),
            EvalCommands::Grade {
                session,
                case,
                left_pass,
                right_pass,
                left_false_supported,
                right_false_supported,
                notes,
                grades_file,
            } => {
                if let Some(gf) = grades_file {
                    return cmd_eval_grade_file(&workspace, PathBuf::from(session).as_path(), gf);
                }
                let cid = case.as_deref().ok_or_else(|| {
                    OntogenError::new("Pass either --grades-file or --case --left-pass --right-pass.")
                })?;
                let lp = left_pass.ok_or_else(|| OntogenError::new("Missing --left-pass"))?;
                let rp = right_pass.ok_or_else(|| OntogenError::new("Missing --right-pass"))?;
                return cmd_eval_grade(
                    &workspace,
                    session,
                    cid,
                    lp,
                    rp,
                    *left_false_supported,
                    *right_false_supported,
                    notes.as_deref(),
                );
            }
            EvalCommands::Unblind { session } => return cmd_eval_unblind(&workspace, session),
        },
        _ => {}
    }

    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    let writes = is_write_command(&cli.command);

    let db = if writes {
        let conn = open_rw(&db_file)?;
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        ensure_schema(&conn)?;
        conn
    } else if db_file.exists() {
        let conn = open_ro(&db_file)?;
        if !check_ro_db_valid(&conn)? {
            open_memory_schema()?
        } else {
            conn
        }
    } else {
        open_memory_schema()?
    };

    let result = match cli.command {
        Commands::Status {
            workflow,
            all_workflows,
            changed,
        } => cmd_status(&db, &workspace, &workflow, all_workflows, changed.as_deref()),
        Commands::Feedback {
            workflow,
            host,
            summary,
            operation_id,
        } => cmd_feedback(&db, &workflow, &host, &summary, operation_id.as_deref()),
        Commands::Propose {
            workflow,
            baseline,
            feedback,
            diagnosis,
            recipe,
            applies_to,
            allow_long,
            operation_id,
        } => cmd_propose(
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
        ),
        Commands::Evaluate {
            candidate,
            report,
            operation_id,
        } => cmd_evaluate(&db, &candidate, &report, operation_id.as_deref()),
        Commands::RunEval {
            candidate,
            suite,
            baseline_dir,
            candidate_dir,
            host,
            timeout,
            setup,
            operation_id,
        } => cmd_run_eval(
            &db,
            &candidate,
            &suite,
            &baseline_dir,
            &candidate_dir,
            &host,
            timeout,
            &setup,
            operation_id.as_deref(),
        ),
        Commands::Suite { sub } => match sub {
            SuiteCommands::Register {
                file,
                workflow,
                operation_id,
            } => cmd_suite_register(&db, &workflow, &file, operation_id.as_deref()),
            SuiteCommands::Show { suite_id } => cmd_suite_show(&db, &suite_id),
        },
        Commands::Review { candidate } => cmd_review(&db, &workspace, &candidate),
        Commands::Approve {
            candidate,
            evaluation,
            export,
            operation_id,
        } => cmd_approve(
            &db,
            &workspace,
            &candidate,
            &evaluation,
            export,
            operation_id.as_deref(),
        ),
        Commands::Rollback {
            workflow,
            revision,
            to,
            reason,
            export,
            operation_id,
        } => cmd_rollback(
            &db,
            &workspace,
            &workflow,
            &revision,
            &to,
            &reason,
            export,
            operation_id.as_deref(),
        ),
        Commands::ExportActive { output } => {
            cmd_export_active(&db, &workspace, output.as_deref())
        }
        Commands::ImportActive {
            source: src,
            operation_id,
        } => cmd_import_active(&db, &workspace, src.as_deref(), operation_id.as_deref()),
        Commands::History { workflow, limit } => {
            cmd_history(&db, workflow.as_deref(), limit)
        }
        Commands::Doctor { .. }
        | Commands::Backup { .. }
        | Commands::Restore { .. }
        | Commands::Verify { .. }
        | Commands::Remember { .. }
        | Commands::Memory { .. }
        | Commands::Eval { .. }
        | Commands::Ui { .. } => {
            unreachable!()
        }
    };

    if writes {
        match &result {
            Ok(_) => db.execute_batch("COMMIT;")?,
            Err(_) => {
                let _ = db.execute_batch("ROLLBACK;");
            }
        }
    }

    result
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(val) => {
            println!("{}", serde_json::to_string_pretty(&val).unwrap());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("ontogen: {err}");
            ExitCode::from(1)
        }
    }
}
