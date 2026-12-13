use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ontogen_advisor::audit::AuditDepth;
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
}

fn main() -> ExitCode {
    let cli = Cli::parse();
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
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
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
