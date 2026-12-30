//! The shell of a coding run, in the words the model reads.

/// Added to the task, where the shell is not the one a model expects.
pub const NOTE: &str = "";
/// What kind of command `run_command` takes.
pub const KIND: &str = "shell";
/// Whose exit code a pipeline reports.
pub const PIPELINE_CODE: &str = "the first failing command's";
/// What a command is run with.
pub const RUN_BY: &str = "with sh -c";
