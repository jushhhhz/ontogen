pub mod commands;
pub mod db;
pub mod error;
pub mod mechanical;
mod python;
pub mod review;
pub mod recipe;
pub mod workspace;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SCHEMA_VERSION: u32 = 2;
pub const DEFAULT_WORKFLOW: &str = "code-verification";
pub const BASELINE_ID: &str = "baseline-v1";
pub const BASELINE: &str = "Read the project's verification guidance and inspect the changed behavior.\n\
Run the documented checks relevant to the affected behavior.\n\
Report the commands run, their results, and any checks that could not be run.";
pub const MIN_CASES: usize = 3;
pub const MAX_CHECKLIST_ITEMS: usize = 15;
pub const SOFT_ITEM_WARN: usize = 8;
pub const SOFT_CHAR_WARN: usize = 2500;
