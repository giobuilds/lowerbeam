//! The shell of a coding run, in the words the model reads.

/// Added to the task, where the shell is not the one a model expects.
pub const NOTE: &str = " Commands are run by Windows PowerShell, not bash: list files with Get-ChildItem, search in them with Select-String, and write paths and variables as PowerShell does.";
/// What kind of command `run_command` takes.
pub const KIND: &str = "PowerShell";
/// Whose exit code a pipeline reports.
pub const PIPELINE_CODE: &str = "the program's, not `tail`'s";
/// What a command is run with.
pub const RUN_BY: &str = "with Windows PowerShell";
