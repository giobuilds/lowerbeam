//! File names: when two are one file, and which are kept from a coding run.

use std::fs;
use std::path::Path;

/// Where the desktop keeps its passwords.
const KEYRINGS: &str = ".local/share/keyrings";

/// Whether two names are one file in the same folder.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b
}

/// Whether the system could take `name` for some other file. Never here.
pub fn odd_name(_: &str) -> bool {
    false
}

/// Why a name is kept out, as `spelled` has it.
pub fn secret_name(name: &str, parent: Option<&str>, spelled: impl Fn(&str, Option<&str>) -> Option<String>) -> Option<String> {
    spelled(name, parent)
}

/// Whether `abs` is where the desktop keeps its passwords.
pub fn in_keyrings(abs: &Path) -> bool {
    let Some(home) = super::folders::home_dir() else { return false };
    // Paths arrive resolved, and the home folder can itself be a link.
    abs.ancestors().any(|dir| dir.ends_with(KEYRINGS)) && [fs::canonicalize(&home).unwrap_or_default(), home].iter().any(|home| abs.starts_with(home.join(KEYRINGS)))
}

/// The real name of what is at `path`, when that is not `name`. A file has one name here.
pub fn goes_by(_: &Path, _: &str) -> Option<String> {
    None
}
